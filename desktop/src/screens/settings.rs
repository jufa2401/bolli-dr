//! Indstillinger (src/dr/views/settings.ts, the TV's views/settings.rs) on core's settings: Live-siden, Undertekster,
//! Tilgængelighed, Kvalitet, OK på et afsnit, Tema and Om, saved in the store at once (the players read the same
//! wishes, the tiles read OK på et afsnit when they are clicked). The TV remote's rows (Fjernbetjening, Farveknapper)
//! are left out: the desktop has a keyboard and a mouse.

use bolli_core::session;
use bolli_core::settings::{self, Effect, SettingId};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, Screen};
use crate::nav::{GridFocus, Key, Move};
use crate::theme;
use crate::ui::Ui;

/// The rows the desktop shows, in the page's order
pub fn shown_settings() -> Vec<&'static settings::Setting> {
    settings::SETTINGS.iter().filter(|s| !matches!(s.id, SettingId::Remote | SettingId::ColourKeys)).collect()
}

pub struct SettingsScreen {
    focus: GridFocus,
    scroll: ScrollHandle,
    placed: bool,
}

impl SettingsScreen {
    pub fn new() -> SettingsScreen {
        SettingsScreen { focus: GridFocus::default(), scroll: ScrollHandle::new(), placed: false }
    }

    fn lengths(&self) -> Vec<usize> {
        shown_settings().iter().map(|s| s.choices.len()).collect()
    }

    /// Each row's focus starts on its current choice
    fn place(&mut self) {
        let s = session::settings();
        let rows = shown_settings();
        for (r, row) in rows.iter().enumerate().rev() {
            self.focus.set(r, s.current_choice(row.id).unwrap_or(0));
        }
        self.placed = true;
    }

    fn pick(&mut self, env: &mut Env) {
        let (r, c) = self.focus.get();
        let Some(row) = shown_settings().get(r).copied() else { return };
        let Some(choice) = row.choices.get(c) else { return };
        if choice.action.is_some() {
            return;
        }
        match session::settings().set(row.id, choice.value) {
            Effect::RebuildLive => env.act(Action::RebuildLive),
            Effect::None | Effect::ApplyRemote | Effect::Reload => {}
        }
    }
}

impl Screen for SettingsScreen {
    fn show(&mut self, _env: &mut Env) {
        if !self.placed {
            self.place();
        }
    }

    fn update(&mut self, _env: &mut Env) -> bool {
        false
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        match key {
            Key::Enter | Key::Space => {
                self.pick(env);
                true
            }
            Key::Left | Key::Right | Key::Up | Key::Down => match self.focus.key(key, &self.lengths()) {
                Move::Moved => {
                    self.scroll.scroll_to_item(self.focus.row);
                    true
                }
                Move::Edge => true,
                Move::AtTop => false,
            },
            _ => false,
        }
    }

    fn click(&mut self, row: usize, col: usize, _double: bool, env: &mut Env) {
        self.focus.set(row, col);
        self.pick(env);
    }

    fn hover(&mut self, row: usize, col: usize, _env: &mut Env) -> bool {
        if self.focus.get() == (row, col) {
            return false;
        }
        self.focus.set(row, col);
        true
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        let s = session::settings();
        let (fr, fc) = self.focus.get();
        let mut list = div().id("settings").size_full().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().gap(px(26.0)).px(theme::PAD).pt(px(24.0)).pb(px(48.0));
        for (r, row) in shown_settings().into_iter().enumerate() {
            if row.id == SettingId::About {
                let (title, paras) = settings::about();
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .max_w(px(820.0))
                        .child(div().text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD).child(row.label))
                        .child(div().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme::white(0.85)).child(format!("{title} (desktop)")))
                        .children(paras.into_iter().map(|p| div().text_size(px(16.0)).line_height(px(23.0)).text_color(theme::white(0.65)).child(p))),
                );
                continue;
            }
            let current = s.current_choice(row.id);
            let pills: Vec<AnyElement> = row
                .choices
                .iter()
                .enumerate()
                .map(|(c, ch)| {
                    let lit = (fr, fc) == (r, c) && ui.focused;
                    let on = current == Some(c);
                    ui.hit(format!("set-{r}-{c}"), r, c)
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(18.0))
                        .h(px(40.0))
                        .rounded(px(20.0))
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(if lit { theme::white(1.0) } else if on { theme::white(0.22) } else { theme::white(0.08) })
                        .text_color(if lit { theme::black(1.0) } else { theme::white(if on { 1.0 } else { 0.75 }) })
                        .hover(|d| d.bg(theme::white(0.3)))
                        .when(on, |d| d.child("✓"))
                        .child(ch.label)
                        .into_any_element()
                })
                .collect();
            // The text of the choice in focus on this row (else the current one)
            let shown = if fr == r { Some(fc) } else { current };
            let text = shown.and_then(|c| row.choices.get(c)).and_then(|c| c.text).unwrap_or("");
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(div().text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme::white(if fr == r { 1.0 } else { 0.8 })).child(row.label))
                    .child(div().flex().flex_wrap().gap(px(10.0)).children(pills))
                    .when(!text.is_empty(), |d| d.child(div().text_size(px(15.0)).text_color(theme::white(0.55)).child(text))),
            );
        }
        div().size_full().bg(theme::bg()).child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::shown_settings;
    use bolli_core::settings::SettingId;

    #[test]
    fn the_tv_remotes_rows_are_left_out_and_ok_pa_et_afsnit_is_shown() {
        let ids: Vec<SettingId> = shown_settings().iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![SettingId::LivePage, SettingId::Subtitles, SettingId::Access, SettingId::Quality, SettingId::OkOnEpisode, SettingId::Theme, SettingId::About]);
    }
}
