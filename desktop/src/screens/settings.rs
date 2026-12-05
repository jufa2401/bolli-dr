//! Indstillinger (src/dr/views/settings.ts, the TV's views/settings.rs) on core's settings: Live-siden, Undertekster,
//! Tilgængelighed, Kvalitet, OK på et afsnit, Tema and Om, saved in the store at once (the players read the same
//! wishes, the tiles read OK på et afsnit when they are clicked). The TV remote's rows (Fjernbetjening, Farveknapper)
//! are left out: the desktop has a keyboard and a mouse. The desktop adds its own row, Tilpas skærmens Hz
//! (`crate::display`), kept in the store beside core's.

use justin_dr_core::session;
use justin_dr_core::settings::{self, Choice, Effect, SettingId};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, Screen};
use crate::display;
use crate::nav::{GridFocus, Key, Move};
use crate::theme;
use crate::ui::Ui;

/// The Om text with this app's own version (core's crate has another one)
pub fn about() -> (String, Vec<String>) {
    // JDR_COMMIT: the commit this binary was built from (scripts/remote-build.sh sets it), the GPL-3.0 source it corresponds to
    settings::about(env!("CARGO_PKG_VERSION"), option_env!("JDR_COMMIT"))
}

/// The rows the desktop shows, in the page's order
pub fn shown_settings() -> Vec<&'static settings::Setting> {
    settings::SETTINGS.iter().filter(|s| !matches!(s.id, SettingId::Remote | SettingId::ColourKeys)).collect()
}

const MATCH_HZ_CHOICES: &[Choice] = &[
    Choice {
        value: "on",
        label: "Til",
        text: Some("I fuld skærm skifter skærmen til 50 Hz (eller 100 Hz) til DR's 25 og 50 billeder i sekundet, når den kan. Så hakker billedet ikke. Tilbage når du går ud af fuld skærm."),
        action: None,
    },
    Choice { value: "off", label: "Fra", text: Some("Skærmen bliver ved sin frekvens; 50 billeder i sekundet på en 60 Hz-skærm hakker en smule."), action: None },
];

/// A row of the page: one of core's settings, or the desktop's own
#[derive(Clone, Copy)]
pub enum Row {
    Core(&'static settings::Setting),
    /// Tilpas skærmens Hz
    MatchHz,
}

impl Row {
    fn label(&self) -> &'static str {
        match self {
            Row::Core(s) => s.label,
            Row::MatchHz => "Tilpas skærmens Hz",
        }
    }

    fn choices(&self) -> &'static [Choice] {
        match self {
            Row::Core(s) => s.choices,
            Row::MatchHz => MATCH_HZ_CHOICES,
        }
    }

    fn current(&self) -> Option<usize> {
        match self {
            Row::Core(s) => session::settings().current_choice(s.id),
            Row::MatchHz => Some(if display::enabled() { 0 } else { 1 }),
        }
    }

    fn set(&self, value: &str) -> Effect {
        match self {
            Row::Core(s) => session::settings().set(s.id, value),
            Row::MatchHz => {
                display::set_enabled(value == "on");
                Effect::None
            }
        }
    }

    fn is_about(&self) -> bool {
        matches!(self, Row::Core(s) if s.id == SettingId::About)
    }
}

/// The page's rows: core's, with Tilpas skærmens Hz after Kvalitet
pub fn rows() -> Vec<Row> {
    let mut out = Vec::new();
    for s in shown_settings() {
        out.push(Row::Core(s));
        if s.id == SettingId::Quality {
            out.push(Row::MatchHz);
        }
    }
    out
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
        rows().iter().map(|r| r.choices().len()).collect()
    }

    /// Each row's focus starts on its current choice
    fn place(&mut self) {
        for (r, row) in rows().iter().enumerate().rev() {
            self.focus.set(r, row.current().unwrap_or(0));
        }
        self.placed = true;
    }

    fn pick(&mut self, env: &mut Env) {
        let (r, c) = self.focus.get();
        let Some(row) = rows().get(r).copied() else { return };
        let Some(choice) = row.choices().get(c) else { return };
        if choice.action.is_some() {
            return;
        }
        match row.set(choice.value) {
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
        let (fr, fc) = self.focus.get();
        let mut list = div().id("settings").size_full().overflow_y_scroll().restrict_scroll_to_axis().track_scroll(&self.scroll).flex().flex_col().gap(px(26.0)).px(theme::PAD).pt(px(24.0)).pb(px(48.0));
        for (r, row) in rows().into_iter().enumerate() {
            if row.is_about() {
                let (title, paras) = about();
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .max_w(px(820.0))
                        .child(div().text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD).child(row.label()))
                        .child(div().text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme::white(0.85)).child(format!("{title} (desktop)")))
                        .children(paras.into_iter().map(|p| div().text_size(px(16.0)).line_height(px(23.0)).text_color(theme::white(0.65)).child(p))),
                );
                continue;
            }
            let current = row.current();
            let pills: Vec<AnyElement> = row
                .choices()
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
            let text = shown.and_then(|c| row.choices().get(c)).and_then(|c| c.text).unwrap_or("");
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(div().text_size(px(21.0)).font_weight(FontWeight::SEMIBOLD).text_color(theme::white(if fr == r { 1.0 } else { 0.8 })).child(row.label()))
                    .child(div().flex().flex_wrap().gap(px(10.0)).children(pills))
                    .when(!text.is_empty(), |d| d.child(div().text_size(px(15.0)).text_color(theme::white(0.55)).child(text))),
            );
        }
        div().size_full().bg(theme::bg()).child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Row, about, rows, shown_settings};
    use justin_dr_core::settings::SettingId;

    #[test]
    fn the_tv_remotes_rows_are_left_out_and_ok_pa_et_afsnit_is_shown() {
        let ids: Vec<SettingId> = shown_settings().iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![SettingId::LivePage, SettingId::Subtitles, SettingId::Access, SettingId::Quality, SettingId::OkOnEpisode, SettingId::Theme, SettingId::About]);
    }

    #[test]
    fn om_is_justins_dr_with_the_desktop_apps_version_and_credits_bolli_dr() {
        let (title, paras) = about();
        assert_eq!(title, format!("Justin's DR {}", env!("CARGO_PKG_VERSION")));
        assert!(paras[0].contains("aktiwers"), "{}", paras[0]);
    }

    #[test]
    fn match_hz_follows_kvalitet_and_is_on_by_default() {
        let labels: Vec<&str> = rows().iter().map(|r| r.label()).collect();
        assert_eq!(labels, vec!["Live-siden", "Undertekster", "Tilgængelighed", "Kvalitet", "Tilpas skærmens Hz", "OK på et afsnit", "Tema", "Om Justin's DR"]);
        // The store is the in-memory one in tests
        assert_eq!(Row::MatchHz.current(), Some(0));
        Row::MatchHz.set("off");
        assert_eq!(Row::MatchHz.current(), Some(1));
        Row::MatchHz.set("on");
        assert_eq!(Row::MatchHz.current(), Some(0));
    }
}
