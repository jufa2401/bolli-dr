//! "Markér som set" and "Markér som ikke set" in the held-OK / right-click panel of the programme page, for both
//! apps: which of the two a title or a season offers, the local mark (the resume store, which every check, "x set"
//! count, Fortsæt/Næste badge and Afspil label is worked out from) and what DR is told. No drawing, no keys.
//!
//! - A title that is not finished offers "Markér som set"; one that is finished offers "Markér som ikke set"; a part
//!   watched one offers both.
//! - Seen is stored as `Watched { position: the end, is_fully_watched }`, not seen as position 0 (what `series::seen`
//!   reads as new), so the page can show it at once. Logged in, DR is told as well (`Account::mark_watched`).
//! - A season's panel (held on its Afspil button) offers the same for every episode shown.

use crate::api::account::Account;
use crate::api::catalog::Item;
use crate::misc::toasts::{toast_marked, toast_season_marked};
use crate::playstate::ResumeStore;
use crate::series::{self, Count, Seen};
use crate::vod::Watched;

pub const LABEL_SEEN: &str = "Markér som set";
pub const LABEL_UNSEEN: &str = "Markér som ikke set";
pub const LABEL_SEASON_SEEN: &str = "Markér sæsonen som set";
pub const LABEL_SEASON_UNSEEN: &str = "Markér sæsonen som ikke set";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Seen,
    Unseen,
}

impl Mark {
    pub fn seen(self) -> bool {
        self == Mark::Seen
    }

    pub fn label(self) -> &'static str {
        if self.seen() { LABEL_SEEN } else { LABEL_UNSEEN }
    }

    pub fn season_label(self) -> &'static str {
        if self.seen() { LABEL_SEASON_SEEN } else { LABEL_SEASON_UNSEEN }
    }
}

/// True for what has a watched state of its own: a single title or an episode (not a season, a series, a link)
pub fn markable(item: &Item) -> bool {
    !item.id.is_empty() && matches!(item.kind.as_str(), "episode" | "program" | "movie")
}

/// What a title offers from its resume entry
pub fn offers(w: Option<&Watched>, duration_s: f64) -> Vec<Mark> {
    match series::seen(w, duration_s) {
        Seen::New => vec![Mark::Seen],
        Seen::Partly(_) => vec![Mark::Seen, Mark::Unseen],
        Seen::Done => vec![Mark::Unseen],
    }
}

/// What a season offers: seen when an episode is not finished, not seen when one is
pub fn season_offers(c: Count) -> Vec<Mark> {
    let mut out = Vec::new();
    if c.total == 0 {
        return out;
    }
    if c.seen < c.total {
        out.push(Mark::Seen);
    }
    if c.seen > 0 {
        out.push(Mark::Unseen);
    }
    out
}

/// What the resume store holds for a title marked as `mark`
pub fn watched_for(mark: Mark, duration_s: f64) -> Watched {
    match mark {
        Mark::Seen => Watched { position: duration_s.max(0.0), is_fully_watched: true },
        Mark::Unseen => Watched { position: 0.0, is_fully_watched: false },
    }
}

/// The local mark: `items` marked in the resume store, so the page works out its checks, count, badge and Afspil from it
pub fn apply(store: &dyn ResumeStore, items: &[Item], mark: Mark) {
    store.merge(items.iter().filter(|i| !i.id.is_empty()).map(|i| (i.id.clone(), watched_for(mark, i.duration as f64))).collect());
}

/// The toast for a mark: a title's ("X" er markeret som set) or a season's (`title`: None)
pub fn toast(title: Option<&str>, mark: Mark) -> String {
    match title {
        Some(t) => toast_marked(t, mark.seen()),
        None => toast_season_marked(mark.seen()),
    }
}

/// Tells DR (blocks: a worker). Logged out there is nobody to tell and it is Ok. Err: the toast saying DR could not be told.
pub fn report(account: &Account, items: &[Item], mark: Mark) -> Result<(), String> {
    if !account.auth().is_logged_in() {
        return Ok(());
    }
    let list: Vec<(String, f64)> = items.iter().filter(|i| !i.id.is_empty()).map(|i| (i.id.clone(), i.duration as f64)).collect();
    account.mark_watched(&list, mark.seen())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::account::{API_LOGIN, PersonalEvent};
    use crate::api::auth::{Auth, Session, Token};
    use crate::api::http::Method;
    use crate::api::http::mock::MockHttp;
    use crate::api::store::{Store, keys};
    use crate::playstate::StoreResume;
    use std::sync::Arc;

    fn ep(id: &str, n: u32, duration: u32) -> Item {
        Item { id: id.into(), kind: "episode".into(), episode_number: n, duration, ..Default::default() }
    }

    fn w(position: f64, fully: bool) -> Option<Watched> {
        Some(Watched { position, is_fully_watched: fully })
    }

    #[test]
    fn a_title_offers_what_it_is_not() {
        // Not started, part watched, finished (by DR's flag and by standing in the last minute)
        assert_eq!(offers(None, 2700.0), [Mark::Seen]);
        assert_eq!(offers(w(0.0, false).as_ref(), 2700.0), [Mark::Seen]);
        assert_eq!(offers(w(600.0, false).as_ref(), 2700.0), [Mark::Seen, Mark::Unseen]);
        assert_eq!(offers(w(600.0, true).as_ref(), 2700.0), [Mark::Unseen]);
        assert_eq!(offers(w(2680.0, false).as_ref(), 2700.0), [Mark::Unseen]);
        assert_eq!((Mark::Seen.label(), Mark::Unseen.label()), ("Markér som set", "Markér som ikke set"));
        assert_eq!((Mark::Seen.season_label(), Mark::Unseen.season_label()), ("Markér sæsonen som set", "Markér sæsonen som ikke set"));
    }

    #[test]
    fn a_season_offers_by_how_many_are_finished() {
        assert_eq!(season_offers(Count { seen: 0, total: 8 }), [Mark::Seen]);
        assert_eq!(season_offers(Count { seen: 3, total: 8 }), [Mark::Seen, Mark::Unseen]);
        assert_eq!(season_offers(Count { seen: 8, total: 8 }), [Mark::Unseen]);
        assert!(season_offers(Count::default()).is_empty());
    }

    #[test]
    fn only_titles_that_play_are_markable() {
        for kind in ["episode", "program", "movie"] {
            assert!(markable(&Item { id: "1".into(), kind: kind.into(), ..Default::default() }), "{kind}");
        }
        for kind in ["season", "show", "link", "channel", "event", "more"] {
            assert!(!markable(&Item { id: "1".into(), kind: kind.into(), ..Default::default() }), "{kind}");
        }
        assert!(!markable(&Item { kind: "episode".into(), ..Default::default() }));
    }

    #[test]
    fn marking_changes_what_the_page_works_out() {
        let store = StoreResume::new(Arc::new(Store::in_memory()));
        let eps = vec![ep("a", 1, 2700), ep("b", 2, 2700), ep("c", 3, 2700)];
        let lookup = |id: &str| store.get(id);
        assert_eq!(series::count(&eps, lookup), Count { seen: 0, total: 3 });
        assert_eq!(series::up_next(&eps, lookup, None), Some(series::UpNext::Start(0)));

        // Episode 1 seen: a check, "1 set", Afspil goes on to episode 2
        apply(&store, &eps[..1], Mark::Seen);
        assert_eq!(series::seen(store.get("a").as_ref(), 2700.0), Seen::Done);
        assert_eq!(series::count(&eps, lookup), Count { seen: 1, total: 3 });
        assert_eq!(series::up_next(&eps, lookup, None), Some(series::UpNext::Next(1)));
        assert_eq!(series::title_label(store.get("a").as_ref(), 2700), "Se igen");

        // Part watched episode 2 marked seen, then the whole season not seen
        store.put("b", Watched { position: 900.0, is_fully_watched: false });
        apply(&store, &eps[1..2], Mark::Seen);
        assert_eq!(series::count(&eps, lookup).seen, 2);
        apply(&store, &eps, Mark::Unseen);
        assert_eq!(series::count(&eps, lookup), Count { seen: 0, total: 3 });
        assert_eq!(series::up_next(&eps, lookup, None), Some(series::UpNext::Start(0)));
        assert_eq!(series::title_label(store.get("a").as_ref(), 2700), "Afspil");

        // The whole season seen: done
        apply(&store, &eps, Mark::Seen);
        assert_eq!(series::up_next(&eps, lookup, None), Some(series::UpNext::Done(0)));
        // A title of unknown length is still finished (DR's flag)
        let film = ep("f", 0, 0);
        apply(&store, std::slice::from_ref(&film), Mark::Seen);
        assert_eq!(series::seen(store.get("f").as_ref(), 0.0), Seen::Done);
    }

    #[test]
    fn the_toasts() {
        assert_eq!(toast(Some("Matador"), Mark::Seen), "\"Matador\" er markeret som set");
        assert_eq!(toast(Some("Matador"), Mark::Unseen), "\"Matador\" er markeret som ikke set");
        assert_eq!(toast(None, Mark::Seen), "Sæsonen er markeret som set");
    }

    fn account(logged_in: bool) -> (Account, Arc<MockHttp>) {
        let store = Arc::new(Store::in_memory());
        if logged_in {
            let now = crate::api::auth::now_ms();
            let t = |v: &str| Token { value: v.into(), issued: now, expires: now + 48 * 3600_000, refreshable: true };
            store.save(keys::SESSION, &Session { refresh_token: "r".into(), account: Some(t("acc")), profile: Some(t("prof")), profile_id: "p".into(), name: "J".into() });
        }
        let http = Arc::new(MockHttp::new());
        (Account::new(Auth::new(store, http.clone())), http)
    }

    #[test]
    fn dr_is_told_when_logged_in_and_not_when_logged_out() {
        let (acc, http) = account(false);
        assert_eq!(report(&acc, &[ep("a", 1, 2700)], Mark::Seen), Ok(()));
        assert!(http.requests().is_empty());
        let (acc, http) = account(true);
        let events = acc.subscribe();
        http.on(Method::Put, API_LOGIN, Ok(""));
        assert_eq!(report(&acc, &[ep("a", 1, 2700), ep("b", 2, 1800)], Mark::Seen), Ok(()));
        let urls: Vec<String> = http.requests().into_iter().map(|r| r.url).collect();
        assert!(urls[0].contains("/watched/a?position=2700&") && urls[1].contains("/watched/b?position=1800&"), "{urls:?}");
        assert_eq!(events.try_recv().unwrap(), PersonalEvent::RefreshPersonal);
    }
}
