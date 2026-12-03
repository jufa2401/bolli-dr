//! What the on-demand player remembers between titles: the user's wishes (subtitles, access service, quality)
//! and where each title was left (resume position, watched), plus the playback cache.
//!
//! Everything lives in memory for now (lost when the app closes). TODO(store.rs, account phase): back `wishes`
//! with the saved settings (the web app's keys `subtitles`, `access`, `choiceLatest`, `quality`; `Wishes::from_saved`)
//! and `ResumeStore` with `store.rs` and DR's `/account/profile/watched` (`vod::parse_watched`), and give
//! `report_to_dr` the login's `Session`; until then DR gets no position (`NoLogin` has no profile token).

use crate::api::playback::{self, NoLogin, PlaybackCache, Wishes};
use crate::net::Net;
use crate::vod::{END_MARGIN_S, Watched};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Where each title was left, by DR's item id
pub trait ResumeStore: Send + Sync {
    fn get(&self, id: &str) -> Option<Watched>;
    fn put(&self, id: &str, w: Watched);
}

#[derive(Default)]
pub struct MemoryResume {
    map: Mutex<HashMap<String, Watched>>,
}

impl ResumeStore for MemoryResume {
    fn get(&self, id: &str) -> Option<Watched> {
        self.map.lock().unwrap().get(id).cloned()
    }

    fn put(&self, id: &str, w: Watched) {
        self.map.lock().unwrap().insert(id.to_string(), w);
    }
}

pub fn resume() -> &'static dyn ResumeStore {
    static STORE: OnceLock<MemoryResume> = OnceLock::new();
    STORE.get_or_init(MemoryResume::default)
}

/// What the store says after the title stood at `position_s` of `duration_s` (0: unknown): watched once it has
/// ended or is within the last minute (the same margin `vod::start_from` does not resume into). DR marks a title
/// fully watched itself from the position it is sent; this is the local copy of that.
pub fn watched_after(position_s: f64, duration_s: f64, ended: bool) -> Watched {
    let near_end = duration_s > 0.0 && position_s > duration_s - END_MARGIN_S;
    Watched { position: position_s, is_fully_watched: ended || near_end }
}

fn wishes_cell() -> &'static Mutex<Wishes> {
    static WISHES: OnceLock<Mutex<Wishes>> = OnceLock::new();
    WISHES.get_or_init(|| Mutex::new(Wishes::default()))
}

pub fn wishes() -> Wishes {
    *wishes_cell().lock().unwrap()
}

pub fn change_wishes(f: impl FnOnce(&mut Wishes)) {
    f(&mut wishes_cell().lock().unwrap());
}

/// DR's stream lookups, kept 2 minutes
pub fn playback_cache() -> &'static PlaybackCache {
    static CACHE: OnceLock<PlaybackCache> = OnceLock::new();
    CACHE.get_or_init(PlaybackCache::default)
}

/// Sends the position to DR (blocks: run it on a worker). Without a login there is no profile to send it to.
pub fn report_to_dr(net: &Net, id: &str, seconds: u64) -> Result<(), String> {
    playback::report_position(net, &NoLogin, id, seconds as f64).map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::playback::{Access, Subtitles};

    #[test]
    fn watched_threshold() {
        // Mid-title: resumable
        assert_eq!(watched_after(600.0, 3000.0, false), Watched { position: 600.0, is_fully_watched: false });
        // Within the last minute, or ended: watched
        assert!(watched_after(2950.0, 3000.0, false).is_fully_watched);
        assert!(!watched_after(2940.0, 3000.0, false).is_fully_watched);
        assert!(watched_after(10.0, 3000.0, true).is_fully_watched);
        // Unknown length: only the end counts
        assert!(!watched_after(5000.0, 0.0, false).is_fully_watched);
    }

    #[test]
    fn resume_store_keeps_the_latest() {
        let s = MemoryResume::default();
        assert!(s.get("1").is_none());
        s.put("1", Watched { position: 90.0, is_fully_watched: false });
        s.put("1", Watched { position: 120.0, is_fully_watched: false });
        assert_eq!(s.get("1").unwrap().position, 120.0);
        assert!(s.get("2").is_none());
    }

    #[test]
    fn wishes_are_shared() {
        change_wishes(|w| w.wish_subtitles(Subtitles::All));
        change_wishes(|w| w.wish_access(Access::Described));
        let w = wishes();
        assert_eq!((w.subtitles, w.access), (Subtitles::All, Access::Described));
        change_wishes(|w| *w = Wishes::default());
    }
}
