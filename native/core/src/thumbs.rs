//! The scrub preview: the keyframe at the scrub target, from the title's HLS I-frame playlist (`iframes`), cut out
//! of its fMP4 (`fmp4`), decrypted for DR's AES-128 titles (`aes128`, the key the player's own playlists use) and
//! decoded to RGBA with OpenH264 (Cisco's software H.264 decoder, compiled from source by `openh264-sys2`, decoder only;
//! a 640x360 keyframe takes ~1.5 ms on an M1 and an estimated 15-40 ms on the TV's ARM cores). Shared by both apps.
//!
//! `Preview` is the UI thread's side: `open` names the title's HLS master (nothing is fetched yet), each scrub
//! press calls `want` with the target and where the next presses would go, `update` (every frame) collects what
//! the workers (`jobs`) finished. Loading starts at the first `want` (the master, the smallest I-frame playlist at
//! least `MIN_WIDTH` wide, its init section: three small requests). One keyframe is fetched at a time, always the
//! newest wish, so a held key never queues work; when the wish is shown the next ones in the scrub's direction are
//! fetched ahead. The last `CACHE_FRAMES` decoded frames are kept (0.9 MB each at 640x360). A title without
//! I-frame playlists (or with DRM on them) scrubs without a picture: `state()` says `Absent`.

use crate::fmp4::{self, AvcConfig};
use crate::iframes::{self, IFrameIndex};
use crate::jobs::{Jobs, Pending};
use crate::net::Net;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// The narrowest I-frame playlist wanted (DR's smallest is 640x360)
pub const MIN_WIDTH: u32 = 320;
/// Decoded frames kept
pub const CACHE_FRAMES: usize = 8;
/// Frames fetched ahead of the target, in the scrub's direction
pub const AHEAD: usize = 2;
const MAX_FRAME_BYTES: u64 = 4 * 1024 * 1024;
const MAX_INIT_BYTES: u64 = 256 * 1024;

/// A decoded keyframe
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Its entry in the I-frame playlist
    pub index: usize,
    /// Where it shows in the title (seconds)
    pub start: f64,
    pub width: u32,
    pub height: u32,
    /// width x height x 4 bytes, R G B A
    pub rgba: Vec<u8>,
}

impl Frame {
    /// As an uncompressed 24-bit BMP (top-down), for a toolkit that takes encoded images (GPUI)
    pub fn to_bmp(&self) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        let row = (w * 3 + 3) & !3;
        let size = 54 + row * h;
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(w as i32).to_le_bytes());
        out.extend_from_slice(&(-(h as i32)).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // BI_RGB
        out.extend_from_slice(&((row * h) as u32).to_le_bytes());
        out.extend_from_slice(&[0x13, 0x0b, 0, 0, 0x13, 0x0b, 0, 0]); // 72 dpi
        out.extend_from_slice(&[0; 8]);
        for y in 0..h {
            for px in self.rgba[y * w * 4..(y + 1) * w * 4].chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0]]);
            }
            out.resize(out.len() + (row - w * 3), 0);
        }
        out
    }
}

/// One H.264 keyframe (Annex B, led by its SPS/PPS) to RGBA: (width, height, pixels). OpenH264's decoder is
/// called directly (`openh264-sys2`): the `openh264` crate's API table also links the encoder, ~330 KB on armv7.
pub fn decode(annex_b: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use openh264_sys2 as sys;
    use std::os::raw::{c_int, c_void};
    use std::ptr::null_mut;

    struct Dec(*mut sys::ISVCDecoder);
    impl Drop for Dec {
        fn drop(&mut self) {
            // SAFETY: created by WelsCreateDecoder and not freed elsewhere; Uninitialize is valid after a failed
            // Initialize too (OpenH264's own wrapper does the same)
            unsafe {
                if let Some(un) = (**self.0).Uninitialize {
                    un(self.0);
                }
                sys::source::APILoader::WelsDestroyDecoder(self.0);
            }
        }
    }
    let len = c_int::try_from(annex_b.len()).map_err(|_| "keyframe too big")?;
    if len == 0 {
        return Err("empty keyframe".into());
    }
    let mut raw: *mut sys::ISVCDecoder = null_mut();
    // SAFETY: the out pointer is valid; a non-zero result or null leaves nothing to free
    if unsafe { sys::source::APILoader::WelsCreateDecoder(&mut raw) } != 0 || raw.is_null() {
        return Err("decoder: not created".into());
    }
    let dec = Dec(raw);
    // SAFETY: `dec.0` points at the decoder's vtable pointer for as long as `dec` lives; every buffer passed below
    // outlives its call, and the picture's planes are read before the decoder is dropped
    unsafe {
        let vt = &**dec.0;
        let params = sys::SDecodingParam {
            pFileNameRestructed: null_mut(),
            uiCpuLoad: 0,
            uiTargetDqLayer: 0,
            eEcActiveIdc: 0,
            bParseOnly: false,
            sVideoProperty: sys::SVideoProperty { size: 0, eVideoBsType: 0 },
        };
        if let Some(set) = vt.SetOption {
            let mut quiet: c_int = sys::WELS_LOG_QUIET as c_int;
            set(dec.0, sys::DECODER_OPTION_TRACE_LEVEL, (&raw mut quiet).cast::<c_void>());
        }
        if (vt.Initialize.ok_or("no Initialize")?)(dec.0, &params) != 0 {
            return Err("decoder: not initialised".into());
        }
        let mut dst = [null_mut::<u8>(); 3];
        let mut info: sys::SBufferInfo = std::mem::zeroed();
        let state = (vt.DecodeFrameNoDelay.ok_or("no DecodeFrameNoDelay")?)(dec.0, annex_b.as_ptr(), len, dst.as_mut_ptr(), &mut info);
        if state != 0 {
            return Err(format!("decode: state {state:#x}"));
        }
        // A decoder that holds the picture back gives it on flush
        if info.iBufferStatus != 1 {
            if let Some(flush) = vt.FlushFrame {
                flush(dec.0, dst.as_mut_ptr(), &mut info);
            }
        }
        if info.iBufferStatus != 1 || dst.iter().any(|p| p.is_null()) {
            return Err("no picture".into());
        }
        let b = info.UsrData.sSystemBuffer;
        let (w, h) = (b.iWidth.max(0) as usize, b.iHeight.max(0) as usize);
        let (ys, uvs) = (b.iStride[0].max(0) as usize, b.iStride[1].max(0) as usize);
        if w == 0 || h == 0 || ys < w || uvs < w.div_ceil(2) {
            return Err(format!("odd picture {w}x{h}"));
        }
        let y = std::slice::from_raw_parts(dst[0], ys * h);
        let u = std::slice::from_raw_parts(dst[1], uvs * h.div_ceil(2));
        let v = std::slice::from_raw_parts(dst[2], uvs * h.div_ceil(2));
        Ok((w as u32, h as u32, i420_to_rgba(y, u, v, w, h, ys, uvs)))
    }
}

/// 4:2:0 planes (limited range, BT.709: DR's HD ladder) to RGBA, integer maths
pub fn i420_to_rgba(y: &[u8], u: &[u8], v: &[u8], w: usize, h: usize, ys: usize, uvs: usize) -> Vec<u8> {
    let mut out = vec![255u8; w * h * 4];
    let clip = |x: i32| (x >> 8).clamp(0, 255) as u8;
    for row in 0..h {
        let (yr, cr) = (&y[row * ys..row * ys + w], row / 2 * uvs);
        let o = &mut out[row * w * 4..(row + 1) * w * 4];
        for (col, px) in o.chunks_exact_mut(4).enumerate() {
            let c = 298 * (yr[col] as i32 - 16) + 128;
            let (d, e) = (u[cr + col / 2] as i32 - 128, v[cr + col / 2] as i32 - 128);
            px[0] = clip(c + 459 * e);
            px[1] = clip(c - 55 * d - 136 * e);
            px[2] = clip(c + 541 * d);
        }
    }
    out
}

/// A title's keyframes, ready to fetch
pub struct Source {
    pub index: IFrameIndex,
    avc: AvcConfig,
    keys: Mutex<HashMap<String, [u8; 16]>>,
}

/// The title's I-frame playlist and decoder setup (blocks: a worker runs it). Ok(None): it has no usable I-frame
/// playlist (none in the master, DRM, no init section): scrubbing goes without a picture.
pub fn load(net: &Net, master_url: &str, min_width: u32) -> Result<Option<Source>, String> {
    let master = net.text(master_url)?;
    let Some(stream) = iframes::pick_stream(&master, master_url, min_width) else { return Ok(None) };
    let index = match iframes::parse_index(&net.text(&stream.url)?, &stream.url) {
        Ok(ix) => ix,
        Err(e) => {
            crate::log(&format!("thumbs: {}: {e}", stream.url));
            return Ok(None);
        }
    };
    let init = net.bytes(&index.init_url, index.init_range, MAX_INIT_BYTES)?;
    let Some(avc) = fmp4::avc_config(&init) else { return Ok(None) };
    crate::log(&format!("thumbs: {} keyframes, {}x{}", index.frames.len(), stream.width, stream.height));
    Ok(Some(Source { index, avc, keys: Mutex::new(HashMap::new()) }))
}

/// Keyframe `i` of a source, fetched, decrypted and decoded (blocks: a worker runs it)
pub fn fetch(net: &Net, src: &Source, i: usize) -> Result<Frame, String> {
    let f = src.index.frames.get(i).ok_or("no such keyframe")?;
    let mut data = net.bytes(&f.url, f.range, MAX_FRAME_BYTES)?;
    if let Some(k) = &f.key {
        let known = src.keys.lock().unwrap().get(&k.url).copied();
        let key = match known {
            Some(key) => key,
            None => {
                let raw = net.bytes(&k.url, None, 64)?;
                let key: [u8; 16] = raw.as_slice().try_into().map_err(|_| format!("key is {} bytes, not 16", raw.len()))?;
                src.keys.lock().unwrap().insert(k.url.clone(), key);
                key
            }
        };
        data = crate::aes128::decrypt(&key, &k.iv, data)?;
    }
    let sample = fmp4::first_sample(&data).ok_or("no sample in the keyframe's fragment")?;
    let (width, height, rgba) = decode(&fmp4::annex_b(&src.avc, sample))?;
    Ok(Frame { index: i, start: f.start, width, height, rgba })
}

/// Whether a preview can show
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not asked yet, or the I-frame playlist is on its way
    Loading,
    /// This title has no preview
    Absent,
    Ready,
}

/// The preview of one player (UI thread)
#[derive(Default)]
pub struct Preview {
    master: Option<String>,
    load: Option<Pending<Option<Source>>>,
    source: Option<Arc<Source>>,
    absent: bool,
    /// The last wish (seconds, and ahead), kept for when the index comes in
    wish: Option<(f64, Vec<f64>)>,
    want: Option<usize>,
    ahead: Vec<usize>,
    busy: Option<(usize, Pending<Frame>)>,
    /// Newest last
    frames: VecDeque<Arc<Frame>>,
    shown: Option<Arc<Frame>>,
    failed: HashSet<usize>,
}

impl Preview {
    pub fn new() -> Preview {
        Preview::default()
    }

    /// The title's HLS master (its upstream address, not a proxy's). The same address again keeps what is loaded.
    pub fn open(&mut self, master_url: &str) {
        if self.master.as_deref() != Some(master_url) {
            *self = Preview { master: Some(master_url.to_string()), ..Preview::default() };
        }
    }

    /// No title (an MP4, the end): nothing to show
    pub fn close(&mut self) {
        *self = Preview::default();
    }

    pub fn state(&self) -> State {
        if self.absent || (self.master.is_none() && self.load.is_none()) {
            State::Absent
        } else if self.source.is_some() {
            State::Ready
        } else {
            State::Loading
        }
    }

    /// The scrub target moved (seconds) and where the next presses would go
    pub fn want(&mut self, jobs: &Jobs, seconds: f64, ahead: &[f64]) {
        if self.absent {
            return;
        }
        if self.source.is_none() && self.load.is_none() {
            let Some(url) = self.master.clone() else { return };
            self.load = Some(jobs.run(move |net| load(net, &url, MIN_WIDTH)));
        }
        self.wish = Some((seconds, ahead.to_vec()));
        let at = |s: f64| self.source.as_ref().and_then(|src| src.index.at(s));
        self.want = at(seconds);
        self.ahead = ahead.iter().filter_map(|&s| at(s)).filter(|&i| Some(i) != self.want).collect();
        self.ahead.dedup();
        if let Some(i) = self.want {
            if let Some(f) = self.cached(i) {
                self.shown = Some(f);
            }
        }
        self.kick(jobs);
    }

    /// The scrub ended: nothing more is fetched (the cache stays for the next scrub)
    pub fn stop(&mut self) {
        self.want = None;
        self.ahead.clear();
        self.wish = None;
        self.shown = None;
    }

    /// The frame to show while scrubbing: the wanted one, or the nearest that arrived until it is in
    pub fn frame(&self) -> Option<&Arc<Frame>> {
        self.shown.as_ref()
    }

    /// Every frame: collects finished work and starts the next. True when the frame to show changed.
    pub fn update(&mut self, jobs: &Jobs) -> bool {
        let mut changed = false;
        if let Some(r) = self.load.as_mut().and_then(|p| p.poll()) {
            self.load = None;
            match r {
                Ok(Some(src)) => {
                    self.source = Some(Arc::new(src));
                    // The wish made while loading, now that the index is known
                    if let Some((s, ahead)) = self.wish.clone() {
                        self.want(jobs, s, &ahead);
                    }
                }
                Ok(None) => self.absent = true,
                Err(e) => {
                    crate::log(&format!("thumbs: {e}"));
                    self.absent = true;
                }
            }
            changed = true;
        }
        if let Some((i, p)) = self.busy.as_mut() {
            let i = *i;
            if let Some(r) = p.poll() {
                self.busy = None;
                match r {
                    Ok(f) => {
                        let f = Arc::new(f);
                        self.frames.retain(|x| x.index != i);
                        self.frames.push_back(f.clone());
                        while self.frames.len() > CACHE_FRAMES {
                            self.frames.pop_front();
                        }
                        if let Some(w) = self.want {
                            let near = |x: usize| x.abs_diff(w);
                            if self.shown.as_ref().is_none_or(|s| near(i) < near(s.index)) {
                                self.shown = Some(f);
                                changed = true;
                            }
                        }
                    }
                    Err(e) => {
                        crate::log(&format!("thumbs: keyframe {i}: {e}"));
                        self.failed.insert(i);
                    }
                }
                self.kick(jobs);
            }
        }
        changed
    }

    fn cached(&mut self, i: usize) -> Option<Arc<Frame>> {
        let at = self.frames.iter().position(|f| f.index == i)?;
        let f = self.frames.remove(at)?;
        self.frames.push_back(f.clone());
        Some(f)
    }

    /// One fetch at a time: the wish first, then the ones ahead
    fn kick(&mut self, jobs: &Jobs) {
        if self.busy.is_some() {
            return;
        }
        let Some(src) = self.source.clone() else { return };
        let have = |i: usize| self.frames.iter().any(|f| f.index == i) || self.failed.contains(&i);
        let next = self.want.into_iter().chain(self.ahead.iter().copied()).find(|&i| !have(i));
        if let Some(i) = next {
            self.busy = Some((i, jobs.run(move |net| fetch(net, &src, i))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fmp4::tests::{TESTSRC, split};

    #[test]
    fn the_fixture_keyframe_decodes_to_its_picture() {
        let (init, frag) = split(TESTSRC);
        let cfg = fmp4::avc_config(init).unwrap();
        let (w, h, px) = decode(&fmp4::annex_b(&cfg, fmp4::first_sample(frag).unwrap())).unwrap();
        assert_eq!((w, h, px.len()), (160, 90, 160 * 90 * 4));
        // testsrc2: not one flat colour, opaque
        let first = &px[..3];
        assert!(px.chunks(4).any(|p| &p[..3] != first));
        assert!(px.chunks(4).all(|p| p[3] == 255));
        // Garbage is an error, not a crash
        assert!(decode(&[0, 0, 0, 1, 0x65, 1, 2, 3]).is_err());
        assert!(decode(&[]).is_err());
    }

    #[test]
    fn yuv_greys_and_primaries() {
        // 2x2, one chroma sample: black, white, mid grey; red
        let px = i420_to_rgba(&[16, 235, 126, 126], &[128], &[128], 2, 2, 2, 1);
        assert_eq!(&px[..4], &[0, 0, 0, 255]);
        assert_eq!(&px[4..8], &[255, 255, 255, 255]);
        assert_eq!(&px[8..11], &[128, 128, 128]);
        // BT.709 red: Y 63, Cb 102, Cr 240
        let red = i420_to_rgba(&[63], &[102], &[240], 1, 1, 1, 1);
        assert!(red[0] > 245 && red[1] < 10 && red[2] < 10, "{red:?}");
    }

    #[test]
    fn bmp_has_the_header_and_rows_padded() {
        let f = Frame { index: 0, start: 0.0, width: 3, height: 2, rgba: vec![10, 20, 30, 255].repeat(6) };
        let b = f.to_bmp();
        assert_eq!(&b[..2], b"BM");
        // 3 px x 3 bytes = 9, padded to 12 per row
        assert_eq!(b.len(), 54 + 12 * 2);
        assert_eq!(u32::from_le_bytes(b[2..6].try_into().unwrap()) as usize, b.len());
        assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -2);
        assert_eq!(&b[54..57], &[30, 20, 10]);
    }

    #[test]
    fn a_preview_without_a_title_is_absent_and_asks_nothing() {
        let jobs = Jobs::new(Net::new(), 0);
        let mut p = Preview::new();
        assert_eq!(p.state(), State::Absent);
        p.want(&jobs, 10.0, &[20.0]);
        assert!(p.load.is_none() && p.frame().is_none());
        p.open("https://example.invalid/master.m3u8");
        assert_eq!(p.state(), State::Loading);
        p.want(&jobs, 10.0, &[20.0]);
        assert!(p.load.is_some());
        // The same title again keeps the load; another starts over
        p.open("https://example.invalid/master.m3u8");
        assert!(p.load.is_some());
        p.open("https://example.invalid/other.m3u8");
        assert!(p.load.is_none());
        p.close();
        assert_eq!(p.state(), State::Absent);
    }

    #[test]
    fn a_cached_wish_shows_at_once_and_nothing_is_fetched() {
        let jobs = Jobs::new(Net::new(), 0);
        let mut p = Preview::new();
        let index = iframes::parse_index(include_str!("../tests/fixtures/iframes_clear.m3u8"), "https://x/i.m3u8").unwrap();
        let avc = AvcConfig { nal_len: 4, sps: vec![vec![0x67]], pps: vec![vec![0x68]] };
        p.master = Some("https://x/m.m3u8".into());
        p.source = Some(Arc::new(Source { index, avc, keys: Mutex::new(HashMap::new()) }));
        let frame = |i: usize| Arc::new(Frame { index: i, start: i as f64 * 10.0, width: 1, height: 1, rgba: vec![0; 4] });
        for i in 0..7 {
            p.frames.push_back(frame(i));
        }
        p.want(&jobs, 35.0, &[45.0, 55.0]);
        assert_eq!(p.state(), State::Ready);
        assert_eq!(p.want, Some(3));
        assert_eq!(p.ahead, vec![4, 5]);
        assert_eq!(p.frame().map(|f| f.index), Some(3));
        // Past the last keyframe: the last one, and nothing ahead of it twice
        p.want(&jobs, 500.0, &[510.0, 520.0]);
        assert_eq!((p.want, p.ahead.clone()), (Some(6), vec![]));
        // Everything wanted is cached: nothing to fetch
        assert!(p.busy.is_none());
        p.stop();
        assert!(p.frame().is_none() && p.want.is_none());
    }
}
