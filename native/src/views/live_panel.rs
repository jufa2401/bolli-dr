//! The panel over a Live screen with a programme's whole text and what can be done with it (src/ui/panel.ts, opened by
//! "MERE" / the blue key): its logo and "DR1  ·  13:05 – 13:45  ·  40 min", the title, the text, and buttons (Se
//! live, Se fra start, Afspil, ...). Left/Right between the buttons, OK does one, Back or Blue close it; the screen
//! under it waits (its keys come here first while it is open). The Live section and the Tv-guide each own one.

use crate::live::actions::{MoreAbout, ProgrammeAction};

use crate::ui::gfx::{Font, black, font, rect, rgba, white};
use crate::ui::theme::*;
use crate::ui::view::{Ctx, Key};
use crate::ui::widgets::{BUTTON_GAP, BUTTON_H, draw_button};

const BOX_X: i32 = 390;
const BOX_Y: i32 = 156;
const BOX_W: i32 = 1140;
const PAD_X: i32 = 72;
const PAD_TOP: i32 = 60;
const PAD_BOTTOM: i32 = 54;
const HEAD_H: i32 = 54;
const TITLE_GAP: i32 = 21;
const TITLE_LINE: i32 = 60;
const TEXT_GAP: i32 = 21;
const TEXT_LINE: i32 = 45;
/// The text's longest (max-height 270 in the web app: 9 lines)
const TEXT_LINES: usize = 9;
const BUTTONS_GAP: i32 = 39;
const BUTTONS_H: i32 = 75;
const F_META: Font = font(24, true);
const F_TITLE: Font = font(51, true);
const F_BODY: Font = font(30, false);
const F_HINT: Font = font(22, true);
const GROUND: crate::sdl::Color = rgba(0x1c, 0x1c, 0x1e, 255);

/// What a key did to the panel
#[derive(Debug, PartialEq)]
pub enum PanelKey<A = ProgrammeAction> {
    /// Not the panel's key: it closes and the screen does what the key does (number keys, colour keys)
    Unused,
    Used,
    Closed,
    /// OK on a button (the panel closed): the screen performs it
    Press(A),
}

/// What a panel shows: a logo, "DR1  ·  13:05 – 13:45  ·  40 min", a title, a text and buttons that each do an `A`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelContent<A> {
    pub logo_url: String,
    pub meta: String,
    pub title: String,
    pub text: String,
    pub buttons: Vec<(String, A)>,
}

impl From<MoreAbout> for PanelContent<ProgrammeAction> {
    fn from(m: MoreAbout) -> Self {
        PanelContent { logo_url: m.logo_url, meta: m.meta, title: m.title, text: m.text, buttons: m.buttons.into_iter().map(|b| (b.label, b.action)).collect() }
    }
}

/// The panel (src/ui/panel.ts): the Live screens' "MERE" panel (`A` = `ProgrammeAction`) and the shell's held-OK panel
pub struct InfoPanel<A = ProgrammeAction> {
    content: Option<PanelContent<A>>,
    index: usize,
    /// The title and text broken into lines, once the first frame knows the fonts
    lines: Option<(Vec<String>, Vec<String>)>,
}

impl<A> Default for InfoPanel<A> {
    fn default() -> Self {
        InfoPanel { content: None, index: 0, lines: None }
    }
}

impl<A: Clone> InfoPanel<A> {
    pub fn open(&mut self, content: impl Into<PanelContent<A>>) {
        self.content = Some(content.into());
        self.index = 0;
        self.lines = None;
    }

    pub fn is_open(&self) -> bool {
        self.content.is_some()
    }

    pub fn close(&mut self) {
        self.content = None;
        self.lines = None;
    }

    pub fn key(&mut self, key: Key) -> PanelKey<A> {
        let Some(c) = &self.content else { return PanelKey::Unused };
        match key {
            Key::Left | Key::Right => {
                let last = c.buttons.len().saturating_sub(1);
                self.index = if key == Key::Left { self.index.saturating_sub(1) } else { (self.index + 1).min(last) };
                PanelKey::Used
            }
            // A held OK does what OK does (panel.ts: `case KEY.OK: case KEY.HOLD`)
            Key::Ok | Key::Hold => {
                let action = c.buttons.get(self.index).map(|b| b.1.clone());
                self.close();
                match action {
                    Some(a) => PanelKey::Press(a),
                    None => PanelKey::Closed,
                }
            }
            Key::Back | Key::Blue => {
                self.close();
                PanelKey::Closed
            }
            Key::Up | Key::Down => PanelKey::Used,
            _ => PanelKey::Unused,
        }
    }

    pub fn draw(&mut self, ctx: &mut Ctx) {
        let Some(c) = &self.content else { return };
        let inner = BOX_W - 2 * PAD_X;
        let (title_lines, text_lines) =
            self.lines.get_or_insert_with(|| (ctx.gfx.wrap(F_TITLE, &c.title, inner, 2), ctx.gfx.wrap(F_BODY, &c.text, inner, TEXT_LINES)));
        let h = PAD_TOP
            + HEAD_H
            + TITLE_GAP
            + title_lines.len() as i32 * TITLE_LINE
            + TEXT_GAP
            + text_lines.len() as i32 * TEXT_LINE
            + BUTTONS_GAP
            + BUTTONS_H
            + PAD_BOTTOM;
        ctx.gfx.fill(rect(0, 0, W, H), black(0.74));
        ctx.gfx.round_fill(rect(BOX_X, BOX_Y, BOX_W, h), 30, GROUND);
        let x = BOX_X + PAD_X;
        let mut y = BOX_Y + PAD_TOP;
        let mut meta_x = x;
        if !c.logo_url.is_empty() {
            let r = rect(x, y, HEAD_H, HEAD_H);
            if let Some((tex, fade)) = ctx.images.get(&c.logo_url) {
                ctx.gfx.image(tex, r, fade);
            }
            ctx.gfx.round_corners(r, 12, GROUND);
            meta_x += HEAD_H + 18;
        }
        let meta = ctx.gfx.fit(F_META, &c.meta, x + inner - meta_x);
        ctx.gfx.text_in(F_META, &meta, meta_x, y, HEAD_H, white(0.6));
        y += HEAD_H + TITLE_GAP;
        for l in title_lines.iter() {
            ctx.gfx.text_in(F_TITLE, l, x, y, TITLE_LINE, white(1.0));
            y += TITLE_LINE;
        }
        y += TEXT_GAP;
        for l in text_lines.iter() {
            ctx.gfx.text_in(F_BODY, l, x, y, TEXT_LINE, white(0.86));
            y += TEXT_LINE;
        }
        y += BUTTONS_GAP;
        let hint = "Tilbage: luk";
        let hw = ctx.gfx.measure(F_HINT, hint);
        ctx.gfx.text_in(F_HINT, hint, x + inner - hw, y, BUTTONS_H, white(0.5));
        let mut bx = x;
        for (i, b) in c.buttons.iter().enumerate() {
            bx += draw_button(ctx.gfx, bx, y + (BUTTONS_H - BUTTON_H) / 2, &b.0, i == self.index) + BUTTON_GAP;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::actions::{Button, ProgrammeAction};

    fn about(buttons: &[(&str, usize)]) -> MoreAbout {
        MoreAbout {
            logo_url: String::new(),
            meta: "DR1  ·  i dag".into(),
            title: "Titel".into(),
            text: "Tekst".into(),
            buttons: buttons.iter().map(|(l, i)| Button { label: l.to_string(), action: ProgrammeAction::WatchLive(*i) }).collect(),
        }
    }

    #[test]
    fn closed_panel_takes_no_keys() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        assert_eq!(p.key(Key::Ok), PanelKey::Unused);
        assert!(!p.is_open());
    }

    #[test]
    fn left_right_move_between_buttons_and_ok_presses_one() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        p.open(about(&[("Se live", 0), ("Se fra start", 1)]));
        assert_eq!(p.key(Key::Left), PanelKey::Used, "stops at the first");
        assert_eq!(p.key(Key::Right), PanelKey::Used);
        assert_eq!(p.key(Key::Right), PanelKey::Used, "stops at the last");
        assert_eq!(p.key(Key::Ok), PanelKey::Press(ProgrammeAction::WatchLive(1)));
        assert!(!p.is_open(), "OK closes it before the action");
    }

    #[test]
    fn ok_without_buttons_just_closes() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        p.open(about(&[]));
        assert_eq!(p.key(Key::Left), PanelKey::Used);
        assert_eq!(p.key(Key::Ok), PanelKey::Closed);
        assert!(!p.is_open());
    }

    #[test]
    fn back_and_blue_close_and_up_down_stay_in() {
        for k in [Key::Back, Key::Blue] {
            let mut p = InfoPanel::<ProgrammeAction>::default();
            p.open(about(&[("Se live", 0)]));
            assert_eq!(p.key(Key::Up), PanelKey::Used);
            assert_eq!(p.key(Key::Down), PanelKey::Used);
            assert!(p.is_open());
            assert_eq!(p.key(k), PanelKey::Closed);
            assert!(!p.is_open());
        }
    }

    #[test]
    fn a_held_ok_presses_like_ok() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        p.open(about(&[("Se live", 0)]));
        assert_eq!(p.key(Key::Hold), PanelKey::Press(ProgrammeAction::WatchLive(0)));
    }

    #[test]
    fn other_keys_are_not_its_own() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        p.open(about(&[("Se live", 0)]));
        assert_eq!(p.key(Key::Digit(2)), PanelKey::Unused);
        assert_eq!(p.key(Key::Red), PanelKey::Unused);
        assert!(p.is_open(), "the screen closes it");
    }

    #[test]
    fn reopening_starts_on_the_first_button() {
        let mut p = InfoPanel::<ProgrammeAction>::default();
        p.open(about(&[("a", 0), ("b", 1)]));
        p.key(Key::Right);
        p.open(about(&[("a", 0), ("b", 1)]));
        assert_eq!(p.key(Key::Ok), PanelKey::Press(ProgrammeAction::WatchLive(0)));
    }
}
