//! HLS playlists: the master's variants and a media playlist's segments (DR's live channels are HLS v3, MPEG-TS)

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub seq: u64,
    pub url: String,
    pub duration: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Media {
    pub segments: Vec<Segment>,
    pub target_duration: f64,
    pub ended: bool,
}

/// Attributes of an #EXT-X-...: line
pub fn attrs(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let body = match line.find(':') {
        Some(i) => &line[i + 1..],
        None => return out,
    };
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let key_start = i;
        while i < b.len() && b[i] != b'=' {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let key = body[key_start..i].trim().to_string();
        i += 1;
        let value;
        if i < b.len() && b[i] == b'"' {
            let start = i + 1;
            let end = body[start..].find('"').map(|e| start + e).unwrap_or(b.len());
            value = body[start..end].to_string();
            i = end + 1;
        } else {
            let start = i;
            while i < b.len() && b[i] != b',' {
                i += 1;
            }
            value = body[start..i].to_string();
        }
        out.push((key, value));
        while i < b.len() && b[i] == b',' {
            i += 1;
        }
    }
    out
}

fn attr<'a>(a: &'a [(String, String)], name: &str) -> Option<&'a str> {
    a.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// url against the playlist it is in
pub fn resolve(url: &str, base: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        return url.to_string();
    }
    let path = base.split('?').next().unwrap_or(base);
    if let Some(rest) = url.strip_prefix('/') {
        let scheme_end = path.find("://").map(|i| i + 3).unwrap_or(0);
        let host_end = path[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(path.len());
        return format!("{}/{}", &path[..host_end], rest);
    }
    match path.rfind('/') {
        Some(i) => format!("{}{}", &path[..=i], url),
        None => url.to_string(),
    }
}

pub fn parse_master(text: &str, base: &str) -> Vec<Variant> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim()).collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !line.starts_with("#EXT-X-STREAM-INF:") {
            continue;
        }
        let Some(uri) = lines[i + 1..].iter().find(|l| !l.is_empty() && !l.starts_with('#')) else {
            continue;
        };
        let a = attrs(line);
        let (width, height) = attr(&a, "RESOLUTION")
            .and_then(|r| r.split_once('x'))
            .map(|(w, h)| (w.parse().unwrap_or(0), h.parse().unwrap_or(0)))
            .unwrap_or((0, 0));
        out.push(Variant {
            url: resolve(uri, base),
            bandwidth: attr(&a, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0),
            width,
            height,
            frame_rate: attr(&a, "FRAME-RATE").and_then(|f| f.parse().ok()).unwrap_or(0.0),
        });
    }
    out
}

/// The best variant up to max_height (most bandwidth among the highest), else the lowest
pub fn pick(variants: &[Variant], max_height: u32) -> Option<&Variant> {
    variants
        .iter()
        .filter(|v| v.height <= max_height)
        .max_by(|a, b| (a.height, a.bandwidth).cmp(&(b.height, b.bandwidth)))
        .or_else(|| variants.iter().min_by_key(|v| v.bandwidth))
}

pub fn parse_media(text: &str, base: &str) -> Media {
    let mut media = Media::default();
    let mut seq = 0u64;
    let mut duration = 0.0;
    for line in text.lines().map(|l| l.trim()) {
        if let Some(v) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            media.target_duration = v.trim().parse().unwrap_or(6.0);
        } else if let Some(v) = line.strip_prefix("#EXTINF:") {
            duration = v.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0);
        } else if line == "#EXT-X-ENDLIST" {
            media.ended = true;
        } else if !line.is_empty() && !line.starts_with('#') {
            media.segments.push(Segment { seq, url: resolve(line, base), duration });
            seq += 1;
        }
    }
    media
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:3\n\
#EXT-X-STREAM-INF:BANDWIDTH=767784,CODECS=\"avc1.4d401f,mp4a.40.2\",RESOLUTION=640x360,FRAME-RATE=25.000\n1.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=6050368,CODECS=\"avc1.640029,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=50.000\n5.m3u8\n\
#EXT-X-STREAM-INF:BANDWIDTH=8604736,CODECS=\"avc1.64002a,mp4a.40.2\",RESOLUTION=1920x1080,FRAME-RATE=50.000\n6.m3u8\n";

    #[test]
    fn master_variants_and_pick() {
        let v = parse_master(MASTER, "https://x.net/hls/live/1/dr1/master.m3u8?t=1");
        assert_eq!(v.len(), 3);
        assert_eq!(v[2].url, "https://x.net/hls/live/1/dr1/6.m3u8");
        assert_eq!((v[2].width, v[2].height, v[2].frame_rate), (1920, 1080, 50.0));
        assert_eq!(pick(&v, 1080).unwrap().height, 1080);
        assert_eq!(pick(&v, 720).unwrap().bandwidth, 6050368);
        assert_eq!(pick(&v, 100).unwrap().height, 360);
    }

    #[test]
    fn media_segments() {
        let m = parse_media(
            "#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXT-X-MEDIA-SEQUENCE:299388712\n#EXTINF:6.000,\n\
#EXT-X-PROGRAM-DATE-TIME:2026-12-03T21:11:09.040Z\n6-299388712.ts\n#EXTINF:6.000,\n6-299388713.ts\n",
            "https://x.net/a/6.m3u8",
        );
        assert_eq!(m.segments.len(), 2);
        assert_eq!(m.segments[1].seq, 299388713);
        assert_eq!(m.segments[1].url, "https://x.net/a/6-299388713.ts");
        assert_eq!(m.target_duration, 7.0);
        assert!(!m.ended);
    }

    #[test]
    fn resolve_absolute_path() {
        assert_eq!(resolve("/b/c.ts", "https://h.net/a/x.m3u8"), "https://h.net/b/c.ts");
    }
}
