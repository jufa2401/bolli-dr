//! MPEG-TS demuxer: PAT -> PMT -> the H.264 (stream type 0x1B) and AAC (0x0F) PIDs, PES packets with their
//! timestamps. Fed bytes as they arrive from the network (any chunking).

pub const TS: usize = 188;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
}

#[derive(Debug)]
pub struct Unit {
    pub kind: Kind,
    /// 90 kHz
    pub pts: Option<u64>,
    pub dts: Option<u64>,
    pub data: Vec<u8>,
}

impl Unit {
    /// Decode timestamp (the PTS when there is no DTS)
    pub fn ts(&self) -> Option<u64> {
        self.dts.or(self.pts)
    }
}

#[derive(Default)]
pub struct Demux {
    partial: Vec<u8>,
    pmt_pid: Option<u16>,
    video_pid: Option<u16>,
    audio_pid: Option<u16>,
    video: Vec<u8>,
    audio: Vec<u8>,
}

impl Demux {
    pub fn new() -> Demux {
        Demux::default()
    }

    /// Bytes in; finished units out (a PES ends when the next one on its PID starts)
    pub fn push(&mut self, mut bytes: &[u8], out: &mut Vec<Unit>) {
        if !self.partial.is_empty() {
            let need = TS - self.partial.len();
            let take = need.min(bytes.len());
            self.partial.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.partial.len() < TS {
                return;
            }
            let pkt = std::mem::take(&mut self.partial);
            self.packet(&pkt, out);
        }
        while bytes.len() >= TS {
            if bytes[0] != 0x47 {
                // Lost sync: find the next sync byte
                match bytes[1..].iter().position(|&b| b == 0x47) {
                    Some(p) => {
                        bytes = &bytes[p + 1..];
                        continue;
                    }
                    None => return,
                }
            }
            let (pkt, rest) = bytes.split_at(TS);
            self.packet(pkt, out);
            bytes = rest;
        }
        self.partial.extend_from_slice(bytes);
    }

    /// The units still being collected (end of stream or of a segment run)
    pub fn flush(&mut self, out: &mut Vec<Unit>) {
        for kind in [Kind::Video, Kind::Audio] {
            let buf = std::mem::take(self.buf(kind));
            if let Some(u) = pes(kind, &buf) {
                out.push(u);
            }
        }
    }

    fn buf(&mut self, kind: Kind) -> &mut Vec<u8> {
        match kind {
            Kind::Video => &mut self.video,
            Kind::Audio => &mut self.audio,
        }
    }

    fn packet(&mut self, p: &[u8], out: &mut Vec<Unit>) {
        let pusi = p[1] & 0x40 != 0;
        let pid = (((p[1] & 0x1f) as u16) << 8) | p[2] as u16;
        let afc = (p[3] >> 4) & 3;
        if afc & 1 == 0 {
            return;
        }
        let mut off = 4;
        if afc & 2 != 0 {
            off += 1 + p[4] as usize;
        }
        if off >= TS {
            return;
        }
        let payload = &p[off..];
        if pid == 0 {
            if pusi {
                self.pat(payload);
            }
        } else if Some(pid) == self.pmt_pid {
            if pusi {
                self.pmt(payload);
            }
        } else {
            let kind = if Some(pid) == self.video_pid {
                Kind::Video
            } else if Some(pid) == self.audio_pid {
                Kind::Audio
            } else {
                return;
            };
            if pusi {
                let done = std::mem::take(self.buf(kind));
                if let Some(u) = pes(kind, &done) {
                    out.push(u);
                }
            }
            // Payload before the first unit start is the tail of a PES we did not see begin
            let buf = self.buf(kind);
            if pusi || !buf.is_empty() {
                buf.extend_from_slice(payload);
            }
        }
    }

    fn section(payload: &[u8]) -> Option<&[u8]> {
        let pointer = *payload.first()? as usize;
        let s = payload.get(1 + pointer..)?;
        let len = ((*s.get(1)? as usize & 0x0f) << 8) | *s.get(2)? as usize;
        s.get(..3 + len)
    }

    fn pat(&mut self, payload: &[u8]) {
        let Some(s) = Self::section(payload) else { return };
        let end = s.len().saturating_sub(4);
        let mut i = 8;
        while i + 4 <= end {
            let program = ((s[i] as u16) << 8) | s[i + 1] as u16;
            let pid = (((s[i + 2] & 0x1f) as u16) << 8) | s[i + 3] as u16;
            if program != 0 {
                self.pmt_pid = Some(pid);
                return;
            }
            i += 4;
        }
    }

    fn pmt(&mut self, payload: &[u8]) {
        let Some(s) = Self::section(payload) else { return };
        if s.len() < 12 {
            return;
        }
        let end = s.len().saturating_sub(4);
        let info = ((s[10] as usize & 0x0f) << 8) | s[11] as usize;
        let mut i = 12 + info;
        while i + 5 <= end {
            let stream_type = s[i];
            let pid = (((s[i + 1] & 0x1f) as u16) << 8) | s[i + 2] as u16;
            let es_info = ((s[i + 3] as usize & 0x0f) << 8) | s[i + 4] as usize;
            match stream_type {
                0x1b if self.video_pid.is_none() => self.video_pid = Some(pid),
                0x0f if self.audio_pid.is_none() => self.audio_pid = Some(pid),
                _ => {}
            }
            i += 5 + es_info;
        }
    }
}

fn timestamp(b: &[u8]) -> u64 {
    (((b[0] as u64 >> 1) & 0x07) << 30)
        | ((b[1] as u64) << 22)
        | (((b[2] as u64) >> 1) << 15)
        | ((b[3] as u64) << 7)
        | ((b[4] as u64) >> 1)
}

/// A PES packet's elementary data and timestamps
fn pes(kind: Kind, b: &[u8]) -> Option<Unit> {
    if b.len() < 9 || b[0] != 0 || b[1] != 0 || b[2] != 1 {
        return None;
    }
    let flags = b[7];
    let header_len = b[8] as usize;
    let start = 9 + header_len;
    if b.len() <= start {
        return None;
    }
    let pts = if flags & 0x80 != 0 && b.len() >= 14 { Some(timestamp(&b[9..14])) } else { None };
    let dts = if flags & 0x40 != 0 && b.len() >= 19 { Some(timestamp(&b[14..19])) } else { None };
    // A PES length (audio sets it) bounds the data; video's is 0 (unbounded)
    let declared = ((b[4] as usize) << 8) | b[5] as usize;
    let end = if declared > 0 { (6 + declared).min(b.len()) } else { b.len() };
    Some(Unit { kind, pts, dts, data: b[start..end].to_vec() })
}

/// The H.264 access unit holds an IDR picture (NAL type 5): a decoder can start there
pub fn is_idr(au: &[u8]) -> bool {
    nal_types(au).any(|t| t == 5)
}

/// NAL unit types in an Annex-B access unit
pub fn nal_types(au: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let mut i = 0;
    std::iter::from_fn(move || {
        while i + 3 < au.len() {
            if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
                i += 3;
                return Some(au[i] & 0x1f);
            }
            i += 1;
        }
        None
    })
}

/// 33-bit timestamp difference b - a, in 90 kHz ticks (wraps)
pub fn ts_diff(a: u64, b: u64) -> i64 {
    const WRAP: i64 = 1 << 33;
    let mut d = (b as i64 - a as i64) % WRAP;
    if d > WRAP / 2 {
        d -= WRAP;
    } else if d < -WRAP / 2 {
        d += WRAP;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_wrap() {
        assert_eq!(ts_diff(100, 190), 90);
        assert_eq!(ts_diff((1 << 33) - 10, 5), 15);
        assert_eq!(ts_diff(5, (1 << 33) - 10), -15);
    }

    #[test]
    fn idr_detection() {
        assert!(is_idr(&[0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x65, 0x88]));
        assert!(!is_idr(&[0, 0, 0, 1, 9, 0xf0, 0, 0, 1, 0x41, 0x9a]));
    }

    /// A real stream: tests/fixtures/sample.ts (ffmpeg testsrc, H.264 + AAC, 2 s) when present
    #[test]
    fn demux_sample() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sample.ts");
        let Ok(data) = std::fs::read(path) else { return };
        let mut d = Demux::new();
        let mut out = Vec::new();
        // Odd chunk sizes, as from the network
        for chunk in data.chunks(1000) {
            d.push(chunk, &mut out);
        }
        d.flush(&mut out);
        let video: Vec<&Unit> = out.iter().filter(|u| u.kind == Kind::Video).collect();
        let audio: Vec<&Unit> = out.iter().filter(|u| u.kind == Kind::Audio).collect();
        assert_eq!(video.len(), 50, "2 s at 25 fps");
        assert!(is_idr(&video[0].data));
        assert!(audio.iter().all(|a| a.data[0] == 0xff && a.data[1] & 0xf0 == 0xf0), "ADTS");
        let frames: usize = audio.iter().map(|a| crate::aac::adts_frames(&a.data).len()).sum();
        assert!(frames >= 90, "2 s at 48 kHz is ~94 AAC frames, got {frames}");
        assert!(video.iter().all(|v| v.pts.is_some()));
    }
}
