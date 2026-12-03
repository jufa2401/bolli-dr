//! LG's NDL DirectMedia API 2 (webOS 5+), loaded from the TV at run time. Layouts follow webosbrew/webos-userland's
//! NDL_directmedia_types.h. Order that works (Moonlight, the Jellyfin native client): DL_Initialize, Init(app id)
//! after SDL has a window, SetAppState(FOREGROUND) (else every frame is dropped silently), Load, then one H.264
//! access unit per VideoPlay. The player has no clock: frames are shown as they arrive, so the caller paces them.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

pub const VIDEO_H264: c_int = 1;
pub const AUDIO_PCM: c_int = 1;
/// NDL's PCM sample-rate enum (not ordered by frequency; 0 = bypass, which takes the pipeline down)
pub fn pcm_rate(hz: u32) -> c_int {
    match hz {
        48000 => 1,
        44100 => 2,
        32000 => 3,
        24000 => 4,
        16000 => 5,
        12000 => 6,
        8000 => 7,
        22050 => 8,
        _ => 1,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VideoInfo {
    pub width: c_int,
    pub height: c_int,
    pub kind: c_int,
    pub unknown1: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PcmInfo {
    pub kind: c_int,
    pub unknown1: c_int,
    pub format: *const c_char,
    pub layout: *const c_char,
    pub channel_mode: *const c_char,
    pub sample_rate: c_int,
}

/// The audio union is 32 bytes and 8-aligned (its Opus arm holds a double)
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct AudioUnion {
    pub bytes: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DataInfo {
    pub video: VideoInfo,
    pub audio: AudioUnion,
}

pub type LoadCallback = extern "C" fn(c_int, i64, *const c_char);

macro_rules! ndl_api {
    ($($field:ident : $sym:literal => fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub struct Ndl {
            _lib: Library,
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }
        impl Ndl {
            pub fn load() -> Result<Ndl, String> {
                unsafe {
                    let lib = Library::new("libNDL_directmedia.so.1").map_err(|e| e.to_string())?;
                    $(let $field = *lib.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>($sym)
                        .map_err(|e| e.to_string())?;)*
                    Ok(Ndl { _lib: lib, $($field,)* })
                }
            }
        }
    };
}

ndl_api! {
    dl_initialize: b"NDL_DirectMedia_DL_Initialize\0" => fn() -> bool;
    init: b"NDL_DirectMediaInit\0" => fn(*const c_char) -> c_int;
    quit: b"NDL_DirectMediaQuit\0" => fn() -> c_int;
    set_app_state: b"NDL_DirectMediaSetAppState\0" => fn(c_int) -> c_int;
    load_media: b"NDL_DirectMediaLoad\0" => fn(*mut DataInfo, LoadCallback) -> c_int;
    unload: b"NDL_DirectMediaUnload\0" => fn() -> c_int;
    get_error: b"NDL_DirectMediaGetError\0" => fn() -> *const c_char;
    video_play: b"NDL_DirectVideoPlay\0" => fn(*mut c_void, u32, i64) -> c_int;
    audio_play: b"NDL_DirectAudioPlay\0" => fn(*mut c_void, u32, i64) -> c_int;
    flush_video: b"NDL_DirectVideoFlushRenderBuffer\0" => fn() -> c_int;
    render_buffer_length: b"NDL_DirectVideoGetRenderBufferLength\0" => fn(*mut c_int) -> c_int;
    audio_available: b"NDL_DirectAudioGetAvailableBufferSize\0" => fn(*mut c_int) -> c_int;
    set_frame_drop_threshold: b"NDL_DirectVideoSetFrameDropThreshold\0" => fn(c_int) -> c_int;
}

/// What a loaded media is (a different one needs an unload and a new load)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    pub width: i32,
    pub height: i32,
    pub rate: u32,
    pub channels: u8,
}

pub struct Player {
    ndl: Ndl,
    pub loaded: Option<Shape>,
    /// When the media was loaded: NDL's timestamps are ms since then, for audio and video alike (as Moonlight's
    /// ss4s does). Stream timestamps restart at every zap; this clock does not, so sound keeps playing after one.
    loaded_at: std::time::Instant,
    // Kept alive while loaded: NDL holds the pointers
    _strings: [CString; 3],
}

extern "C" fn on_event(kind: c_int, value: i64, text: *const c_char) {
    let t = if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text).to_string_lossy().into_owned() } };
    crate::log(&format!("ndl event {kind} {value} {}", &t[..t.len().min(160)]));
}

impl Player {
    pub fn new(app_id: &str) -> Result<Player, String> {
        let ndl = Ndl::load()?;
        let id = CString::new(app_id).unwrap();
        unsafe {
            if !(ndl.dl_initialize)() {
                return Err("NDL_DirectMedia_DL_Initialize failed".into());
            }
            if (ndl.init)(id.as_ptr()) != 0 {
                return Err(format!("NDL_DirectMediaInit: {}", error(&ndl)));
            }
            (ndl.set_app_state)(0);
        }
        Ok(Player {
            ndl,
            loaded: None,
            loaded_at: std::time::Instant::now(),
            _strings: [CString::new("S16LE").unwrap(), CString::new("interleaved").unwrap(), CString::new("stereo").unwrap()],
        })
    }

    pub fn error(&self) -> String {
        error(&self.ndl)
    }

    /// Loads the decoder for shape (unloading a different one first)
    pub fn load(&mut self, shape: Shape) -> Result<(), String> {
        if self.loaded == Some(shape) {
            return Ok(());
        }
        self.unload();
        let pcm = PcmInfo {
            kind: AUDIO_PCM,
            unknown1: 0,
            format: self._strings[0].as_ptr(),
            layout: self._strings[1].as_ptr(),
            channel_mode: self._strings[2].as_ptr(),
            sample_rate: pcm_rate(shape.rate),
        };
        let mut audio = AudioUnion { bytes: [0; 32] };
        // 24 bytes on the TV's 32-bit ARM (it would not fit the union with 64-bit pointers)
        const { assert!(size_of::<PcmInfo>() <= 32 || cfg!(target_pointer_width = "64")) };
        if size_of::<PcmInfo>() > 32 {
            return Err("PCM info does not fit (64-bit build)".into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(&pcm as *const PcmInfo as *const u8, audio.bytes.as_mut_ptr(), size_of::<PcmInfo>());
        }
        let mut info = DataInfo {
            video: VideoInfo { width: shape.width, height: shape.height, kind: VIDEO_H264, unknown1: 0 },
            audio,
        };
        let r = unsafe { (self.ndl.load_media)(&mut info, on_event) };
        if r != 0 {
            return Err(format!("NDL_DirectMediaLoad({}x{}): {}", shape.width, shape.height, self.error()));
        }
        unsafe {
            (self.ndl.set_app_state)(0);
            // Frames are queued ahead on purpose (the feeder's lead): do not let NDL drop them for that
            let r = (self.ndl.set_frame_drop_threshold)(12);
            crate::log(&format!("NDL frame drop threshold 12: {r}"));
        }
        self.loaded = Some(shape);
        self.loaded_at = std::time::Instant::now();
        Ok(())
    }

    pub fn unload(&mut self) {
        if self.loaded.take().is_some() {
            unsafe { (self.ndl.unload)() };
        }
    }

    fn pts(&self) -> i64 {
        self.loaded_at.elapsed().as_millis() as i64
    }

    pub fn video(&self, au: &[u8]) -> bool {
        unsafe { (self.ndl.video_play)(au.as_ptr() as *mut c_void, au.len() as u32, self.pts()) == 0 }
    }

    pub fn audio(&self, pcm: &[i16]) -> bool {
        unsafe { (self.ndl.audio_play)(pcm.as_ptr() as *mut c_void, (pcm.len() * 2) as u32, self.pts()) == 0 }
    }

    /// Free bytes in NDL's audio buffer
    pub fn audio_free(&self) -> i32 {
        let mut n = 0;
        unsafe { (self.ndl.audio_available)(&mut n) };
        n
    }

    pub fn flush(&self) {
        unsafe { (self.ndl.flush_video)() };
    }

    /// Frames waiting in the render queue
    pub fn queued_frames(&self) -> i32 {
        let mut n = 0;
        unsafe { (self.ndl.render_buffer_length)(&mut n) };
        n
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.unload();
        unsafe { (self.ndl.quit)() };
    }
}

fn error(ndl: &Ndl) -> String {
    unsafe {
        let p = (ndl.get_error)();
        if p.is_null() { "?".into() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The layout NDL reads (webos-userland, 32-bit ARM): 16 bytes of video, the audio union at 16, 48 in all
    #[test]
    fn data_info_layout() {
        assert_eq!(std::mem::offset_of!(DataInfo, audio), 16);
        assert_eq!(size_of::<DataInfo>(), 48);
        assert_eq!(size_of::<VideoInfo>(), 16);
    }
}
