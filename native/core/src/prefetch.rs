//! Fetching ahead (src/dr/api/catalog.ts `prefetchSoon`, main.ts `onPageAhead` / `prepareItem`, vod-player.ts
//! `prepareStart`): once the focus has rested on a tile for PREFETCH_MS, what it opens is fetched in the background (its
//! detail page, a link's page, a list's first page) so opening it is instant; the page's backdrop picture is fetched too.
//! One timer for the whole app: only one screen has focus. The picture is fetched only when the TV has memory to spare
//! (it showed ~330 MB available with swap in use; a 1080p backdrop is 6.5 MB as a texture).

use crate::api::catalog::{Item, Row, opens_detail};

/// Focus must rest this long on a tile before its page is fetched (catalog.ts `PREFETCH_MS`)
pub const PREFETCH_MS: u64 = 400;
/// The backdrop picture is fetched ahead only with at least this much memory available (kB)
pub const MIN_AVAILABLE_KB: u64 = 160 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A detail page or a link's page
    Page(String),
    /// A "Se alle" tile: the list's first page
    List(Box<Row>),
}

/// What the item opens, if there is something to fetch for it
pub fn target(item: &Item) -> Option<Target> {
    if let Some(list) = &item.list {
        return Some(Target::List(list.clone()));
    }
    if opens_detail(item) || (item.kind == "link" && !item.path.is_empty()) {
        return Some(Target::Page(item.path.clone()));
    }
    None
}

/// The one timer: `soon` restarts it (None clears it), `poll` says once when it is due
#[derive(Debug, Default)]
pub struct PrefetchSoon {
    pending: Option<(Target, u64)>,
}

impl PrefetchSoon {
    pub fn soon(&mut self, item: Option<&Item>, now_ms: u64) {
        self.pending = item.and_then(target).map(|t| (t, now_ms + PREFETCH_MS));
    }

    pub fn poll(&mut self, now_ms: u64) -> Option<Target> {
        match &self.pending {
            Some((_, due)) if now_ms >= *due => self.pending.take().map(|(t, _)| t),
            _ => None,
        }
    }
}

/// `MemAvailable` of /proc/meminfo, in kB
pub fn parse_available_kb(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|l| l.strip_prefix("MemAvailable:")).and_then(|r| r.trim().trim_end_matches("kB").trim().parse().ok())
}

/// Whether there is memory for pictures fetched ahead (unknown: yes, the picture cache has its own cap)
pub fn memory_ok(available_kb: Option<u64>) -> bool {
    available_kb.is_none_or(|kb| kb >= MIN_AVAILABLE_KB)
}

pub fn memory_available_kb() -> Option<u64> {
    parse_available_kb(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, path: &str) -> Item {
        Item { id: "1".into(), kind: kind.into(), path: path.into(), ..Default::default() }
    }

    #[test]
    fn a_programme_a_link_and_a_se_alle_tile_have_something_to_fetch() {
        assert_eq!(target(&item("episode", "/saeson/x/episode/1")), Some(Target::Page("/saeson/x/episode/1".into())));
        assert_eq!(target(&item("link", "/kategorier/dokumentar")), Some(Target::Page("/kategorier/dokumentar".into())));
        let all = Item { list: Some(Box::new(Row { id: "r".into(), ..Default::default() })), ..item("more", "") };
        assert!(matches!(target(&all), Some(Target::List(r)) if r.id == "r"));
        // Channels, a link without a path, a programme without a page
        assert_eq!(target(&item("channel", "/kanal/20875")), None);
        assert_eq!(target(&item("link", "")), None);
        assert_eq!(target(&item("episode", "")), None);
    }

    #[test]
    fn focus_must_rest_for_400_ms_and_the_timer_is_one() {
        let mut p = PrefetchSoon::default();
        p.soon(Some(&item("episode", "/a")), 1000);
        assert_eq!(p.poll(1399), None);
        // A move restarts it and replaces the target
        p.soon(Some(&item("episode", "/b")), 1300);
        assert_eq!(p.poll(1500), None);
        assert_eq!(p.poll(1700), Some(Target::Page("/b".into())));
        assert_eq!(p.poll(2000), None, "once");
        // Nothing to fetch (or None) clears a pending one
        p.soon(Some(&item("episode", "/c")), 3000);
        p.soon(None, 3100);
        assert_eq!(p.poll(4000), None);
        p.soon(Some(&item("episode", "/c")), 5000);
        p.soon(Some(&item("channel", "/kanal/1")), 5100);
        assert_eq!(p.poll(6000), None);
    }

    #[test]
    fn memory_is_read_from_meminfo() {
        let text = "MemTotal:        1800000 kB\nMemFree:           50000 kB\nMemAvailable:     337920 kB\nSwapTotal: 1 kB\n";
        assert_eq!(parse_available_kb(text), Some(337_920));
        assert_eq!(parse_available_kb("MemTotal: 1 kB\n"), None);
        assert!(memory_ok(Some(337_920)));
        assert!(!memory_ok(Some(100 * 1024)));
        assert!(memory_ok(None), "unknown: the picture cache has its own cap");
    }
}
