//! OK held on a tile (Google TV's remote has neither LIST nor 0): its text and what can be done with it, in the panel
//! (src/dr/ui/actions.ts `holdKey`): Åbn (open it; none on its own page), Tilføj til Min liste, Fjern fra <liste>. Not a
//! programme (a channel, a link, "Se alle"): no panel, and the held OK acts as OK.

use crate::api::account::listable;
use crate::api::catalog::{Item, UserList};
use crate::misc::toasts::NO_TEXT;
use crate::session::{to_account, to_account_list};
use crate::ui::view::{Action, Ctx};
use crate::views::live_panel::PanelContent;

/// What a button of the held-OK panel does (performed by the shell)
#[derive(Debug, Clone, PartialEq)]
pub enum HoldAction {
    /// Åbn: what OK does on the tile
    Open(Item),
    /// An episode plays (as OK does on the detail page's episodes)
    Play(Item),
    AddToList(Item),
    RemoveFrom(UserList, Item),
}

/// What the panel's first button does
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OpenWith<'a> {
    /// No button: it is open already (the programme's own page)
    Nothing,
    /// "Åbn"
    Open,
    /// "Afspil"
    Play,
    #[allow(dead_code)]
    Label(&'a str),
}

/// `holdKey`: the panel for `item` in a row of `list` (None: not one of the user's lists); None when it is not a programme
pub fn hold_content(item: &Item, list: Option<UserList>, open: OpenWith) -> Option<PanelContent<HoldAction>> {
    if !listable(&to_account(item), item.list.is_some()) {
        return None;
    }
    let mut buttons: Vec<(String, HoldAction)> = Vec::new();
    match open {
        OpenWith::Nothing => {}
        OpenWith::Open => buttons.push(("Åbn".into(), HoldAction::Open(item.clone()))),
        OpenWith::Play => buttons.push(("Afspil".into(), HoldAction::Play(item.clone()))),
        OpenWith::Label(l) => buttons.push((l.into(), HoldAction::Open(item.clone()))),
    }
    if list != Some(UserList::Bookmarks) {
        buttons.push(("Tilføj til Min liste".into(), HoldAction::AddToList(item.clone())));
    }
    if let Some(l) = list {
        buttons.push((format!("Fjern fra {}", to_account_list(l).name()), HoldAction::RemoveFrom(l, item.clone())));
    }
    // DR's subtitle is often the end of the title already
    let sub = if !item.subtitle.is_empty() && !item.title.contains(&item.subtitle) { item.subtitle.clone() } else { String::new() };
    let year = if item.year > 0 { item.year.to_string() } else { String::new() };
    let meta = [sub, year].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
    Some(PanelContent {
        logo_url: String::new(),
        meta,
        title: item.title.clone(),
        text: if item.description.is_empty() { NO_TEXT.to_string() } else { item.description.clone() },
        buttons,
    })
}

/// A held OK on `item`: the panel opens (true), or the key is not used (false: the shell acts as OK)
pub fn hold_key(ctx: &mut Ctx, item: Option<&Item>, list: Option<UserList>, open: OpenWith) -> bool {
    match item.and_then(|it| hold_content(it, list, open)) {
        Some(content) => {
            ctx.act(Action::Hold(content));
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str) -> Item {
        Item { id: "7".into(), kind: kind.into(), title: "Deadline".into(), subtitle: "Sæson 2".into(), year: 2024, description: "Nyheder.".into(), ..Default::default() }
    }

    fn labels(c: &PanelContent<HoldAction>) -> Vec<&str> {
        c.buttons.iter().map(|b| b.0.as_str()).collect()
    }

    #[test]
    fn a_tile_in_a_dr_row_gets_open_and_add() {
        let c = hold_content(&item("episode"), None, OpenWith::Open).unwrap();
        assert_eq!(labels(&c), ["Åbn", "Tilføj til Min liste"]);
        assert_eq!((c.title.as_str(), c.meta.as_str(), c.text.as_str()), ("Deadline", "Sæson 2  ·  2024", "Nyheder."));
    }

    #[test]
    fn the_users_lists_add_a_remove_button_and_min_liste_has_no_add() {
        let c = hold_content(&item("program"), Some(UserList::Continue), OpenWith::Open).unwrap();
        assert_eq!(labels(&c), ["Åbn", "Tilføj til Min liste", "Fjern fra Se videre"]);
        let c = hold_content(&item("program"), Some(UserList::Bookmarks), OpenWith::Open).unwrap();
        assert_eq!(labels(&c), ["Åbn", "Fjern fra Min liste"]);
        assert!(matches!(&c.buttons[1].1, HoldAction::RemoveFrom(UserList::Bookmarks, i) if i.id == "7"));
    }

    #[test]
    fn the_programmes_own_page_has_no_open_button_and_an_episode_plays() {
        assert_eq!(labels(&hold_content(&item("show"), None, OpenWith::Nothing).unwrap()), ["Tilføj til Min liste"]);
        let c = hold_content(&item("episode"), None, OpenWith::Play).unwrap();
        assert_eq!(labels(&c), ["Afspil", "Tilføj til Min liste"]);
        assert!(matches!(c.buttons[0].1, HoldAction::Play(_)));
    }

    #[test]
    fn what_is_not_a_programme_has_no_panel() {
        for kind in ["link", "channel", "event", "more"] {
            assert!(hold_content(&item(kind), None, OpenWith::Open).is_none(), "{kind}");
        }
        let all = Item { list: Some(Box::default()), ..item("program") };
        assert!(hold_content(&all, None, OpenWith::Open).is_none());
    }

    #[test]
    fn meta_skips_a_subtitle_the_title_has_and_text_falls_back() {
        let it = Item { title: "Rejsen til Sæson 2".into(), subtitle: "Sæson 2".into(), description: String::new(), ..item("episode") };
        let c = hold_content(&it, None, OpenWith::Open).unwrap();
        assert_eq!(c.meta, "2024");
        assert_eq!(c.text, NO_TEXT);
        let bare = Item { subtitle: String::new(), year: 0, ..item("episode") };
        assert_eq!(hold_content(&bare, None, OpenWith::Open).unwrap().meta, "");
    }
}
