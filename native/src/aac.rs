//! AAC in ADTS frames (DR: AAC-LC, 48 kHz stereo) decoded to interleaved 16-bit PCM with symphonia: NDL's
//! webOS 5 audio input takes PCM, MP3 or Opus, not AAC.

use symphonia::core::audio::{Channels, SampleBuffer, SignalSpec};
use symphonia::core::codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_AAC};
use symphonia::core::formats::Packet;

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Audio object type (2 = LC)
    pub object_type: u8,
    pub rate_index: u8,
    pub channels: u8,
}

impl Format {
    pub fn rate(&self) -> u32 {
        RATES.get(self.rate_index as usize).copied().unwrap_or(48000)
    }

    /// AudioSpecificConfig (ISO 14496-3 1.6.2.1)
    pub fn asc(&self) -> [u8; 2] {
        let v: u16 = ((self.object_type as u16) << 11) | ((self.rate_index as u16) << 7) | ((self.channels as u16) << 3);
        v.to_be_bytes()
    }
}

/// The ADTS frames in a PES payload: format and raw AAC data of each
pub fn adts_frames(data: &[u8]) -> Vec<(Format, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 7 <= data.len() {
        let h = &data[i..];
        if h[0] != 0xff || h[1] & 0xf0 != 0xf0 {
            i += 1;
            continue;
        }
        let protection_absent = h[1] & 1 == 1;
        let format = Format {
            object_type: (h[2] >> 6) + 1,
            rate_index: (h[2] >> 2) & 0x0f,
            channels: ((h[2] & 1) << 2) | (h[3] >> 6),
        };
        let frame_len = (((h[3] & 3) as usize) << 11) | ((h[4] as usize) << 3) | ((h[5] as usize) >> 5);
        let header = if protection_absent { 7 } else { 9 };
        if frame_len < header || i + frame_len > data.len() {
            break;
        }
        out.push((format, &data[i + header..i + frame_len]));
        i += frame_len;
    }
    out
}

pub struct AacDecoder {
    format: Option<Format>,
    dec: Option<Box<dyn Decoder>>,
    samples: Option<SampleBuffer<i16>>,
}

impl AacDecoder {
    pub fn new() -> AacDecoder {
        AacDecoder { format: None, dec: None, samples: None }
    }

    /// The PCM (interleaved i16) of one raw AAC frame; a new format makes a new decoder
    pub fn decode(&mut self, format: Format, raw: &[u8]) -> Result<&[i16], String> {
        if self.format != Some(format) || self.dec.is_none() {
            let channels = match format.channels {
                1 => Channels::FRONT_LEFT,
                _ => Channels::FRONT_LEFT | Channels::FRONT_RIGHT,
            };
            let mut params = CodecParameters::new();
            params
                .for_codec(CODEC_TYPE_AAC)
                .with_sample_rate(format.rate())
                .with_channels(channels)
                .with_extra_data(Box::new(format.asc()));
            let dec = symphonia::default::get_codecs()
                .make(&params, &DecoderOptions::default())
                .map_err(|e| format!("AAC decoder: {e}"))?;
            self.dec = Some(dec);
            self.format = Some(format);
            self.samples = None;
        }
        let dec = self.dec.as_mut().unwrap();
        let packet = Packet::new_from_slice(0, 0, 1024, raw);
        let decoded = dec.decode(&packet).map_err(|e| format!("AAC: {e}"))?;
        let spec: SignalSpec = *decoded.spec();
        let frames = decoded.capacity() as u64;
        if self.samples.as_ref().map(|s| s.capacity() < decoded.capacity() * spec.channels.count()).unwrap_or(true) {
            self.samples = Some(SampleBuffer::<i16>::new(frames, spec));
        }
        let sb = self.samples.as_mut().unwrap();
        sb.copy_interleaved_ref(decoded);
        Ok(sb.samples())
    }

    pub fn format(&self) -> Option<Format> {
        self.format
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asc_lc_48k_stereo() {
        let f = Format { object_type: 2, rate_index: 3, channels: 2 };
        assert_eq!(f.asc(), [0x11, 0x90]);
        assert_eq!(f.rate(), 48000);
    }

    #[test]
    fn adts_header() {
        // AAC-LC, 48 kHz, stereo, frame length 10 (7 header + 3 data), protection absent
        let len: usize = 10;
        let frame = [
            0xff, 0xf1, 0x4c, 0x80 | ((len >> 11) as u8 & 3), (len >> 3) as u8, ((len & 7) << 5) as u8 | 0x1f, 0xfc, 1, 2, 3,
        ];
        let frames = adts_frames(&frame);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0, Format { object_type: 2, rate_index: 3, channels: 2 });
        assert_eq!(frames[0].1, &[1, 2, 3]);
    }

    /// Decodes the fixture's audio when present: 1024 stereo samples per frame
    #[test]
    fn decode_sample() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sample.ts");
        let Ok(data) = std::fs::read(path) else { return };
        let mut d = crate::ts::Demux::new();
        let mut out = Vec::new();
        d.push(&data, &mut out);
        d.flush(&mut out);
        let mut dec = AacDecoder::new();
        let mut decoded = 0;
        for u in out.iter().filter(|u| u.kind == crate::ts::Kind::Audio) {
            for (f, raw) in adts_frames(&u.data) {
                let pcm = dec.decode(f, raw).unwrap();
                assert_eq!(pcm.len(), 2048);
                decoded += 1;
            }
        }
        assert!(decoded > 80, "2 s of 48 kHz audio is ~94 frames, got {decoded}");
    }
}
