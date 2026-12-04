//! The Tv-guide (src/dr/views/guide.ts, the TV's views/guide.rs): every channel's programmes on a time line, a red
//! line at now, the window sliding in half hours as the focus moves. Left/Right go along a channel, Up/Down to the
//! programme of the channel above or below at the same time. Enter: a coming programme says when it airs, one on
//! now plays the channel, one that is over plays on demand (core's `pick_programme`).

use std::sync::Arc;

use bolli_core::api::schedules::{self, Programme};
use bolli_core::api::catalog::{Images, Item};
use bolli_core::danish_time::{MIN_MS, danish_clock};
use bolli_core::jobs::Pending;
use bolli_core::live::actions::{Pick, ProgrammeAction, ProgrammeItem, pick_programme};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, Live, Screen};
use crate::nav::Key;
use crate::theme;
use crate::ui::Ui;

const HALF_HOUR: i64 = 30 * MIN_MS;
/// Logical px per minute of the time line
const PX_PER_MIN: f32 = 5.0;
const LOGO_W: f32 = 120.0;
const ROW_H: f32 = 56.0;
const ROW_GAP: f32 = 6.0;

/// The guide's first half hour for a moment: the half hour before the one it falls in
pub fn origin_for(now_ms: i64) -> i64 {
    now_ms.div_euclid(HALF_HOUR) * HALF_HOUR - HALF_HOUR
}

/// The programme of `list` at `t` (else the first one after it, else the last)
pub fn programme_at(list: &[Programme], t: i64) -> Option<usize> {
    if list.is_empty() {
        return None;
    }
    list.iter().position(|p| p.start <= t && t < p.end).or_else(|| list.iter().position(|p| p.start > t)).or(Some(list.len() - 1))
}

/// The window start that shows `p` when the window is `span` ms wide (moving in half hours)
pub fn slide(window: i64, span: i64, p: &Programme) -> i64 {
    let mut w = window;
    while p.start < w && p.end <= w + HALF_HOUR / 2 {
        w -= HALF_HOUR;
    }
    while p.start >= w + span {
        w += HALF_HOUR;
    }
    w
}

/// A programme as the on-demand player's item
pub fn vod_item(p: &ProgrammeItem) -> Item {
    Item {
        id: p.id.clone(),
        kind: p.kind.to_string(),
        title: p.title.clone(),
        subtitle: p.subtitle.clone(),
        description: p.description.clone(),
        path: p.path.clone(),
        duration: p.duration_s.max(0) as u32,
        images: Images { tile: p.image.clone(), ..Default::default() },
        ..Default::default()
    }
}

pub struct GuideScreen {
    row: usize,
    cell: usize,
    window: i64,
    /// The time Up/Down keeps (the focused programme's start, within the window)
    anchor: i64,
    guides: Vec<Pending<(String, Arc<Vec<Programme>>)>>,
    asked: bool,
    started: bool,
    scroll: ScrollHandle,
    last_vw: f32,
}

impl GuideScreen {
    pub fn new() -> GuideScreen {
        GuideScreen { row: 0, cell: 0, window: 0, anchor: 0, guides: Vec::new(), asked: false, started: false, scroll: ScrollHandle::new(), last_vw: 0.0 }
    }

    fn list<'a>(&self, live: &'a Live, row: usize) -> &'a [Programme] {
        live.state.channels.get(row).map(|c| live.state.programmes_for(c)).unwrap_or(&[])
    }

    fn span(vw: f32) -> i64 {
        (((vw - 2.0 * theme::PAD_F - LOGO_W) / PX_PER_MIN) as i64) * MIN_MS
    }

    /// The focus to the programme at the anchor time in `row`
    fn focus_row(&mut self, live: &Live, row: usize) {
        self.row = row;
        let list = self.list(live, row);
        self.cell = programme_at(list, self.anchor.max(self.window)).unwrap_or(0);
    }

    fn focus_cell(&mut self, live: &Live, cell: usize, span: i64) {
        let list = self.list(live, self.row);
        if let Some(p) = list.get(cell) {
            self.cell = cell;
            self.window = slide(self.window, span, p);
            self.anchor = p.start.max(self.window);
        }
    }

    fn pick(&mut self, env: &mut Env) {
        let Some(c) = env.live.state.channels.get(self.row).cloned() else { return };
        let Some(p) = self.list(env.live, self.row).get(self.cell).cloned() else { return };
        match pick_programme(self.row, &p, &c, env.now_ms) {
            Pick::Toast(t) => env.toast(t),
            Pick::Do(ProgrammeAction::WatchLive(i)) => env.act(Action::PlayLive(i)),
            Pick::Do(ProgrammeAction::PlayOnDemand(item)) => env.act(Action::PlayVod { item: vod_item(&item), playlist: Vec::new(), from: None }),
            Pick::Do(ProgrammeAction::StartOver(s)) => env.act(Action::PlayVod { item: vod_item(&s.item), playlist: Vec::new(), from: Some(s.from_s as f64) }),
        }
    }
}

impl Screen for GuideScreen {
    fn show(&mut self, env: &mut Env) {
        if !self.started {
            self.started = true;
            self.window = origin_for(env.now_ms);
            self.anchor = env.now_ms;
        }
    }

    fn update(&mut self, env: &mut Env) -> bool {
        let mut changed = false;
        // Each channel's own guide (6 hours each way), once the channels are here
        if !self.asked && env.live.loaded {
            self.asked = true;
            let now = env.now_ms;
            for c in &env.live.state.channels {
                let (id, cache) = (c.id.clone(), env.live.guide_cache.clone());
                self.guides.push(env.jobs.run(move |net| schedules::fetch_guide(net, &cache, &id, now, schedules::GUIDE_HOURS).map(|g| (id.clone(), g))));
            }
            self.focus_row(env.live, 0);
            changed = true;
        }
        for g in &mut self.guides {
            if let Some(Ok((id, list))) = g.poll() {
                changed |= env.live.state.set_guide(&id, list);
            }
        }
        self.guides.retain(|g| g.waiting());
        if changed {
            let row = self.row;
            self.focus_row(env.live, row);
        }
        changed
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        let n = env.live.state.channels.len();
        if n == 0 {
            return false;
        }
        // The span the window last drew at (a 1280 window before the first frame)
        let span = Self::span(self.vw());
        match key {
            Key::Up if self.row == 0 => return false,
            Key::Up => self.focus_row(env.live, self.row - 1),
            Key::Down if self.row + 1 < n => self.focus_row(env.live, self.row + 1),
            Key::Left if self.cell > 0 => self.focus_cell(env.live, self.cell - 1, span),
            Key::Right => self.focus_cell(env.live, self.cell + 1, span),
            Key::Enter | Key::Space => self.pick(env),
            Key::Back | Key::Delete => return false,
            _ => {}
        }
        self.scroll.scroll_to_item(self.row);
        true
    }

    fn click(&mut self, row: usize, col: usize, _double: bool, env: &mut Env) {
        self.row = row;
        self.cell = col;
        if let Some(p) = self.list(env.live, row).get(col) {
            self.anchor = p.start.max(self.window);
        }
        self.pick(env);
    }

    fn hover(&mut self, row: usize, col: usize, env: &mut Env) -> bool {
        if (self.row, self.cell) == (row, col) {
            return false;
        }
        self.row = row;
        self.cell = col;
        if let Some(p) = self.list(env.live, row).get(col) {
            self.anchor = p.start.max(self.window);
        }
        true
    }

    fn tick_ms(&self) -> u64 {
        if self.guides.is_empty() { 30_000 } else { 200 }
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        self.last_vw = ui.vw;
        let live = ui.live;
        let span = Self::span(ui.vw);
        let x_of = |t: i64, w: i64| ((t - w) as f32 / MIN_MS as f32) * PX_PER_MIN;
        let window = self.window;
        let track_w = ui.vw - 2.0 * theme::PAD_F - LOGO_W;
        // Half-hour marks
        let marks: Vec<AnyElement> = (0..=(span / HALF_HOUR))
            .map(|k| {
                let t = window + k * HALF_HOUR;
                div().absolute().left(px(x_of(t, window))).top_0().text_size(px(14.0)).text_color(theme::white(0.6)).child(danish_clock(t)).into_any_element()
            })
            .collect();
        let head = div().flex().h(px(28.0)).child(div().w(px(LOGO_W))).child(div().relative().w(px(track_w)).h_full().overflow_hidden().children(marks));
        let mut rows = div().id("guide").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().gap(px(ROW_GAP));
        if live.state.channels.is_empty() {
            rows = rows.child(div().text_size(px(19.0)).text_color(theme::white(0.6)).child(live.error.clone().unwrap_or_else(|| "Henter kanalerne …".into())));
        }
        let mut focused_programme: Option<(Programme, String)> = None;
        for (r, c) in live.state.channels.iter().enumerate() {
            let logo = ui.image(&schedules::logo_url(c, 40));
            let list = live.state.programmes_for(c);
            let mut cells: Vec<AnyElement> = Vec::new();
            for (k, p) in list.iter().enumerate() {
                if p.end <= window || p.start >= window + span {
                    continue;
                }
                let x0 = x_of(p.start.max(window), window);
                let x1 = x_of(p.end.min(window + span), window);
                let focus = (r, k) == (self.row, self.cell);
                if focus {
                    focused_programme = Some((p.clone(), c.title.clone()));
                }
                let lit = focus && ui.focused;
                let on = p.start <= ui.now_ms && ui.now_ms < p.end;
                let past = p.end <= ui.now_ms;
                cells.push(
                    ui.hit(format!("g-{r}-{k}"), r, k)
                        .absolute()
                        .left(px(x0))
                        .top_0()
                        .w(px((x1 - x0 - 4.0).max(4.0)))
                        .h(px(ROW_H))
                        .rounded(px(8.0))
                        .px(px(10.0))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .overflow_hidden()
                        .bg(if lit { theme::white(1.0) } else if on { theme::white(0.16) } else { theme::white(0.07) })
                        .text_color(if lit { theme::black(1.0) } else { theme::white(if past { 0.55 } else { 0.9 }) })
                        .hover(|d| d.bg(theme::white(0.25)))
                        .child(div().text_size(px(15.0)).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().truncate().child(p.title.clone()))
                        .child(div().text_size(px(12.0)).opacity(0.7).whitespace_nowrap().child(p.start_clock.clone()))
                        .into_any_element(),
                );
            }
            rows = rows.child(
                div()
                    .flex()
                    .h(px(ROW_H))
                    .child(div().w(px(LOGO_W)).h_full().flex().items_center().when_some(logo, |d, l| d.child(img(l).w(px(40.0)).h(px(40.0)).object_fit(ObjectFit::Contain))).when(logo_missing(c), |d| d.child(c.title.clone())))
                    .child(div().relative().w(px(track_w)).h_full().overflow_hidden().children(cells)),
            );
        }
        let now_x = x_of(ui.now_ms, window);
        let now_line = (now_x >= 0.0 && now_x <= track_w).then(|| div().absolute().top(px(8.0)).bottom_0().left(theme::PAD + px(LOGO_W + now_x)).w(px(2.0)).bg(theme::live_red()));
        let info = focused_programme.map(|(p, channel)| {
            div()
                .px(theme::PAD)
                .py(px(14.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(px(15.0)).text_color(theme::white(0.6)).child(format!("{channel}  ·  {}", bolli_core::live::state::programme_when(&p, ui.now_ms))))
                .child(div().text_size(px(22.0)).font_weight(FontWeight::BOLD).child(p.title.clone()))
                .child(div().text_size(px(15.0)).text_color(theme::white(0.8)).line_clamp(2).child(p.description.clone()))
        });
        div()
            .size_full()
            .bg(theme::bg())
            .flex()
            .flex_col()
            .child(div().relative().flex_1().min_h_0().flex().flex_col().px(theme::PAD).pt(px(8.0)).child(head).child(rows).when_some(now_line, |d, l| d.child(l)))
            .when_some(info, |d, i| d.child(i))
            .into_any_element()
    }
}

fn logo_missing(c: &schedules::Channel) -> bool {
    c.logo.is_empty()
}

impl GuideScreen {
    fn vw(&self) -> f32 {
        if self.last_vw > 0.0 { self.last_vw } else { 1280.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::{HALF_HOUR, origin_for, programme_at, slide};
    use bolli_core::api::schedules::Programme;
    use bolli_core::danish_time::HOUR_MS;

    fn p(start_min: i64, end_min: i64) -> Programme {
        Programme { start: start_min * 60_000, end: end_min * 60_000, ..Default::default() }
    }

    #[test]
    fn origin_is_the_half_hour_before() {
        assert_eq!(origin_for(HOUR_MS + 10 * 60_000), HOUR_MS - HALF_HOUR);
        assert_eq!(origin_for(HOUR_MS), HOUR_MS - HALF_HOUR);
    }

    #[test]
    fn the_programme_at_a_time() {
        let list = [p(0, 30), p(30, 90), p(120, 150)];
        assert_eq!(programme_at(&list, 40 * 60_000), Some(1));
        // A gap: the next one
        assert_eq!(programme_at(&list, 100 * 60_000), Some(2));
        assert_eq!(programme_at(&list, 999 * 60_000), Some(2));
        assert_eq!(programme_at(&[], 0), None);
    }

    #[test]
    fn the_window_slides_in_half_hours() {
        let span = 3 * HOUR_MS;
        // Starts after the window: moves on until it is in
        assert_eq!(slide(0, span, &p(200, 230)), HALF_HOUR);
        // Ended before the window: moves back
        assert_eq!(slide(HOUR_MS, span, &p(0, 20)), 0);
        // In the window: stays
        assert_eq!(slide(0, span, &p(30, 60)), 0);
    }
}
