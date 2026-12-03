//! DR's public catalogue API (no login): the live channels and their HLS addresses

use crate::net::Net;

const API: &str = "https://production-cdn.dr-massive.com/api";
const COMMON: &str = "device=web_browser&lang=da";
/// DR's "Se live tv" list
const LIVE_LIST_ID: &str = "155156";

#[derive(Debug, Clone)]
pub struct Channel {
    pub id: String,
    pub title: String,
    pub hls: String,
    pub hls_backup: String,
}

pub fn channels(net: &Net) -> Result<Vec<Channel>, String> {
    let url = format!("{API}/lists/{LIVE_LIST_ID}?page_size=24&sub=Anonymous&{COMMON}");
    let json: serde_json::Value = serde_json::from_str(&net.text(&url)?).map_err(|e| format!("channels: {e}"))?;
    let usable = |v: Option<&serde_json::Value>| -> String {
        v.and_then(|s| s.as_str()).filter(|s| !s.is_empty() && *s != "na").unwrap_or("").to_string()
    };
    let mut out = Vec::new();
    for item in json["items"].as_array().into_iter().flatten() {
        let hls = usable(item["customFields"].get("hlsURL"));
        if item["type"].as_str() != Some("channel") || hls.is_empty() {
            continue;
        }
        out.push(Channel {
            id: item["id"].to_string().trim_matches('"').to_string(),
            title: item["title"].as_str().unwrap_or("?").to_string(),
            hls,
            hls_backup: usable(item["customFields"].get("hlsAlternativeURL")),
        });
    }
    if out.is_empty() {
        return Err("DR returned no live channels".into());
    }
    Ok(out)
}
