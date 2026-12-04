//! A minimal DR catalog fetch for the spike: the front page's rows and the live channels.
//!
//! TODO(bolli-core): replace this module with `bolli-core` (native/core, branch jf/core-split) once it lands;
//! its catalog parser, image URLs and schedules are the full versions of what is sketched here.

use serde_json::Value;

pub const API: &str = "https://production-cdn.dr-massive.com/api";
const QUERY: &str = "device=web_browser&lang=da&sub=Anonymous";
/// The list of DR's live channels (DR1, DR2, DR Ramasjang, ...)
pub const CHANNELS_LIST: &str = "155156";

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub id: String,
    pub title: String,
    /// DR's raw image URL (ResizeImage service); size it with [`image_url`]
    pub image: String,
    pub path: String,
    /// A live channel's HLS master playlist
    pub hls: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub tiles: Vec<Tile>,
    /// A list DR sends without items (loaded on demand)
    pub list_id: Option<String>,
}

pub fn front_page_url() -> String {
    format!("{API}/page?path=/&{QUERY}&segments=drtv")
}

pub fn channels_url() -> String {
    format!("{API}/lists/{CHANNELS_LIST}?page_size=24&{QUERY}")
}

fn str_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A usable HLS address (DR writes "na" or "" for none)
fn usable(v: &Value) -> Option<String> {
    v.as_str().filter(|s| s.starts_with("http")).map(str::to_string)
}

pub fn parse_tile(item: &Value) -> Option<Tile> {
    let images = &item["images"];
    let image = ["tile", "wallpaper", "square"].iter().map(|k| str_of(&images[*k])).find(|s| !s.is_empty())?;
    Some(Tile {
        id: str_of(&item["id"]),
        title: str_of(&item["title"]),
        image,
        path: str_of(&item["path"]),
        hls: usable(&item["customFields"]["hlsURL"]),
    })
}

/// The front page's list rows, in order: rows with artwork, and lists DR sends empty (their `list_id` set, to be
/// fetched); custom entries are skipped
pub fn parse_front_page(page: &Value) -> Vec<Row> {
    let Some(entries) = page["entries"].as_array() else { return Vec::new() };
    entries
        .iter()
        .filter_map(|e| {
            let list = &e["list"];
            let tiles: Vec<Tile> = list["items"].as_array()?.iter().filter_map(parse_tile).collect();
            let title = [&e["title"], &list["title"]].iter().map(|v| str_of(v)).find(|s| !s.is_empty()).unwrap_or_default();
            let id = str_of(&list["id"]);
            if tiles.is_empty() && (id.is_empty() || title.is_empty()) {
                return None;
            }
            let list_id = (tiles.is_empty()).then_some(id);
            Some(Row { title, tiles, list_id })
        })
        .collect()
}

pub fn list_url(id: &str, page_size: usize) -> String {
    format!("{API}/lists/{id}?page_size={page_size}&{QUERY}")
}

/// Live channels with a playable HLS address
pub fn parse_channels(list: &Value) -> Vec<Tile> {
    list["items"].as_array().map(|a| a.iter().filter_map(parse_tile).filter(|t| t.hls.is_some()).collect()).unwrap_or_default()
}

fn set_param(url: &str, key: &str, value: &str) -> String {
    let needle_q = format!("?{key}=");
    let needle_a = format!("&{key}=");
    let at = url.find(&needle_q).or_else(|| url.find(&needle_a));
    match at {
        None => format!("{url}{}{key}={value}", if url.contains('?') { "&" } else { "?" }),
        Some(i) => {
            let start = i + 1 + key.len() + 1;
            let end = url[start..].find('&').map(|e| start + e);
            format!("{}{value}{}", &url[..start], end.map(|e| &url[e..]).unwrap_or(""))
        }
    }
}

/// DR's image server resizes: a URL for the size drawn (physical pixels), as WebP or JPEG
pub fn image_url(url: &str, width: u32, height: u32, format: &str) -> String {
    if !url.contains("/ResizeImage/") {
        return url.to_string();
    }
    let mut out = set_param(url, "Format", &format!("'{format}'"));
    out = set_param(&out, "Quality", if format == "png" { "85" } else { "75" });
    out = set_param(&out, "Width", &width.to_string());
    out = set_param(&out, "Height", &height.to_string());
    if !out.contains("ResizeAction=") {
        out.push_str("&ResizeAction='fill'&HorizontalAlignment='center'&VerticalAlignment='top'");
    }
    out
}

const UA: &str = "bolli-desktop/0.1";

pub fn get_json(url: &str) -> Result<Value, String> {
    let mut res = ureq::get(url).header("User-Agent", UA).call().map_err(|e| format!("{url}: {e}"))?;
    res.body_mut().with_config().limit(16 * 1024 * 1024).read_json::<Value>().map_err(|e| format!("{url}: {e}"))
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut res = ureq::get(url).header("User-Agent", UA).call().map_err(|e| format!("{url}: {e}"))?;
    res.body_mut().with_config().limit(8 * 1024 * 1024).read_to_vec().map_err(|e| format!("{url}: {e}"))
}

/// The front page with its first `max_rows` rows filled (empty lists fetched one by one)
pub fn fetch_front_page(max_rows: usize, tiles: usize) -> Result<Vec<Row>, String> {
    let mut rows = get_json(&front_page_url()).map(|v| parse_front_page(&v))?;
    let mut out = Vec::new();
    for mut row in rows.drain(..) {
        if out.len() >= max_rows {
            break;
        }
        if let Some(id) = row.list_id.take() {
            match get_json(&list_url(&id, tiles)) {
                Ok(v) => row.tiles = v["items"].as_array().map(|a| a.iter().filter_map(parse_tile).collect()).unwrap_or_default(),
                Err(e) => eprintln!("bolli-desktop: list {id}: {e}"),
            }
        }
        row.tiles.truncate(tiles);
        if !row.tiles.is_empty() {
            out.push(row);
        }
    }
    Ok(out)
}

pub fn fetch_channels() -> Result<Vec<Tile>, String> {
    get_json(&channels_url()).map(|v| parse_channels(&v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn image_url_sets_size_and_format() {
        let u = image_url("https://x/api/ResizeImage/$value?Format='png'&Quality=85&EntityId='1'&Width=2533&Height=1424", 480, 270, "webp");
        assert_eq!(
            u,
            "https://x/api/ResizeImage/$value?Format='webp'&Quality=75&EntityId='1'&Width=480&Height=270&ResizeAction='fill'&HorizontalAlignment='center'&VerticalAlignment='top'"
        );
        assert_eq!(image_url("https://x/plain.jpg", 1, 1, "jpg"), "https://x/plain.jpg");
        let fit = image_url("https://x/ResizeImage/l?ResizeAction='fit'", 66, 66, "png");
        assert!(fit.contains("Format='png'") && fit.contains("Quality=85") && !fit.contains("HorizontalAlignment"));
    }

    #[test]
    fn front_page_rows_keep_lazy_lists_and_skip_custom_entries() {
        let page = json!({"entries": [
            {"type": "ListEntry", "title": "", "list": {"title": "Populære", "items": [
                {"id": 1, "title": "A", "path": "/a", "images": {"tile": "https://i/ResizeImage/a"}},
                {"id": 2, "title": "No art", "images": {}}
            ]}},
            {"type": "ListEntry", "title": "Senere", "list": {"id": 559086, "items": []}},
            {"type": "ListEntry", "title": "Tom", "list": {"items": []}},
            {"type": "CustomEntry", "title": "X"}
        ]});
        let rows = parse_front_page(&page);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Populære");
        assert_eq!(rows[0].list_id, None);
        assert_eq!(rows[0].tiles, vec![Tile { id: "1".into(), title: "A".into(), image: "https://i/ResizeImage/a".into(), path: "/a".into(), hls: None }]);
        assert_eq!((rows[1].title.as_str(), rows[1].list_id.as_deref(), rows[1].tiles.len()), ("Senere", Some("559086"), 0));
    }

    #[test]
    fn channels_need_a_usable_hls_url() {
        let list = json!({"items": [
            {"id": "20875", "title": "DR1", "images": {"tile": "t1"}, "customFields": {"hlsURL": "https://live/dr1/master.m3u8"}},
            {"id": "1", "title": "Dead", "images": {"tile": "t"}, "customFields": {"hlsURL": "na"}}
        ]});
        let ch = parse_channels(&list);
        assert_eq!(ch.len(), 1);
        assert_eq!(ch[0].hls.as_deref(), Some("https://live/dr1/master.m3u8"));
    }
}
