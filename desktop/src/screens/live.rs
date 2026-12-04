//! Live TV (src/dr/views/live.ts and player/live-player.ts, the TV's views/live.rs and live_player.rs): the channel
//! list with now/next and a progress bar from DR's schedules, the focused channel playing in the preview box after
//! the focus rests 150 ms, and the channel full screen (Enter, a double click or a click on the box) with its info
//! bar, zapping with Up/Down (channels off air are skipped) and the number keys 1-4.

use bolli_core::api::schedules::{self, Channel};
use bolli_core::live::player as liveplay;
use bolli_core::live::state::{CHANNEL_KEYS, PREVIEW_MS};
use bolli_core::playstate;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, Live, Screen};
use crate::media::{NowPlaying, Remote};
use crate::nav::{GridFocus, Key, Move};
use crate::player::{PlayState, VideoRect};
use crate::theme;
use crate::ui::{self, Ui};

/// The info bar on the full-screen channel hides after this long
const INFO_MS: u64 = 5000;

/// The channel's stream for the user's wishes (subtitles / DR1syn variants), as the TV tunes it. AVPlayer picks the
/// master's variant itself, so the master plays as it is.
pub fn stream_url(c: &Channel) -> String {
    let wishes = playstate::live_wishes();
    let variant = liveplay::variant_for(c, &wishes);
    liveplay::stream_for(c, variant, wishes.quality_height).url().to_string()
}

/// A channel's Now Playing: the programme on now, the channel, the programme's picture (else the channel's logo)
pub fn live_now_playing(live: &Live, index: usize, now_ms: i64, playing: bool) -> NowPlaying {
    let c = live.state.channels.get(index).cloned().unwrap_or_default();
    let nn = live.state.now_next(&c, now_ms);
    let (title, artwork_url) = match nn.now {
        Some(p) if !p.image.is_empty() => (p.title.clone(), schedules::image_url(&p.image, 640, 360, schedules::ImageFormat::Jpg)),
        Some(p) => (p.title.clone(), schedules::logo_url(&c, 256)),
        None => (if c.off_air.is_empty() { c.title.clone() } else { c.off_air.clone() }, schedules::logo_url(&c, 256)),
    };
    NowPlaying {
        title,
        programme: c.title.clone(),
        artwork_url,
        elapsed: 0.0,
        duration: None,
        playing,
        live: true,
        can_skip: false,
        has_next: zap_target(live, index, 1, now_ms).is_some_and(|i| i != index),
    }
}

/// The channel `step` away from `from` that is on air (the TV's CH+/CH−), wrapping
pub fn zap_target(live: &Live, from: usize, step: i32, now_ms: i64) -> Option<usize> {
    let n = live.state.channels.len() as i32;
    if n == 0 {
        return None;
    }
    let mut i = from as i32;
    for _ in 0..n {
        i = (i + step).rem_euclid(n);
        let c = &live.state.channels[i as usize];
        if live.state.on_air(c, now_ms) {
            return Some(i as usize);
        }
    }
    None
}

/// The preview box in the window (logical px): right of the list, under the menu
fn preview_box(vw: f32) -> (f32, f32, f32, f32) {
    let w = (vw * 0.44).clamp(320.0, 760.0);
    let h = w * 9.0 / 16.0;
    (vw - theme::PAD_F - w, theme::MENU_H_F + 16.0, w, h)
}

pub struct LiveScreen {
    focus: GridFocus,
    /// When the focused channel starts playing in the box (the app's clock), None when it does
    preview_due: Option<u64>,
    scroll: ScrollHandle,
    /// The box's channel and whether its picture runs
    previewing: Option<usize>,
}

impl LiveScreen {
    pub fn new() -> LiveScreen {
        LiveScreen { focus: GridFocus::default(), preview_due: Some(0), scroll: ScrollHandle::new(), previewing: None }
    }

    fn index(&self) -> usize {
        self.focus.row
    }

    fn rest(&mut self, env: &Env) {
        self.preview_due = Some(env.mono_ms + PREVIEW_MS as u64);
    }
}

impl Screen for LiveScreen {
    fn show(&mut self, env: &mut Env) {
        // Back from full screen or another section: the box plays again
        self.rest(env);
    }

    fn hide(&mut self, _env: &mut Env) {
        self.previewing = None;
    }

    fn update(&mut self, env: &mut Env) -> bool {
        let n = env.live.state.channels.len();
        if n > 0 && self.focus.row >= n {
            self.focus.set(n - 1, 0);
        }
        if let Some(due) = self.preview_due
            && env.mono_ms >= due
            && n > 0
        {
            self.preview_due = None;
            let c = env.live.state.channels[self.index()].clone();
            if env.live.state.on_air(&c, env.now_ms) {
                if let Err(e) = env.video.tune(&stream_url(&c)) {
                    eprintln!("bolli-desktop: preview {}: {e}", c.title);
                }
                self.previewing = Some(self.index());
            } else {
                env.video.stop();
                self.previewing = None;
            }
            return true;
        }
        false
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        let lengths = vec![1; env.live.state.channels.len()];
        match key {
            Key::Enter | Key::Space if !lengths.is_empty() => {
                env.act(Action::PlayLive(self.index()));
                true
            }
            Key::Up | Key::Down => match self.focus.key(key, &lengths) {
                Move::Moved => {
                    self.scroll.scroll_to_item(self.focus.row);
                    self.rest(env);
                    true
                }
                Move::Edge => true,
                Move::AtTop => false,
            },
            _ => false,
        }
    }

    fn click(&mut self, row: usize, _col: usize, double: bool, env: &mut Env) {
        // Row usize::MAX: the box
        if row == usize::MAX || double {
            if row != usize::MAX {
                self.focus.set(row, 0);
            }
            env.act(Action::PlayLive(self.index()));
            return;
        }
        if self.focus.row != row {
            self.focus.set(row, 0);
            self.rest(env);
        }
    }

    fn hover(&mut self, _row: usize, _col: usize, _env: &mut Env) -> bool {
        // The list follows clicks, not the pointer: hovering would zap the box
        false
    }

    fn can_focus(&self) -> bool {
        true
    }

    fn tick_ms(&self) -> u64 {
        if self.preview_due.is_some() { 50 } else { 1000 }
    }

    fn video_rect(&self, vw: f32, _vh: f32) -> Option<VideoRect> {
        let (x, y, w, h) = preview_box(vw);
        Some(VideoRect { x, y, w, h })
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        // The app hands the live data in through the Ui's owner: read it from the app's copy
        let live = ui.live;
        let rows = live.state.rows(ui.now_ms);
        let focused = self.index();
        let (_, _, bw, bh) = preview_box(ui.vw);
        // The box's column ends at the right margin, where `preview_box` puts the video
        let list_w = ui.vw - bw - theme::PAD_F - 32.0;
        let mut list = div().id("channels").w(px(list_w)).h_full().overflow_y_scroll().track_scroll(&self.scroll).flex().flex_col().gap(px(8.0)).pl(theme::PAD).pt(px(16.0)).pb(px(40.0));
        if rows.is_empty() {
            let text = live.error.clone().unwrap_or_else(|| "Henter kanalerne …".into());
            list = list.child(div().text_size(px(19.0)).text_color(theme::white(0.6)).child(text));
        }
        for (i, r) in rows.iter().enumerate() {
            let lit = i == focused && ui.focused;
            let current = i == focused;
            let logo = ui.image(&r.logo_url);
            list = list.child(
                ui.hit(format!("ch-{i}"), i, 0)
                    .flex()
                    .items_center()
                    .gap(px(18.0))
                    .px(px(16.0))
                    .py(px(12.0))
                    .rounded(px(14.0))
                    .bg(if lit { theme::white(0.16) } else if current { theme::white(0.07) } else { theme::black(0.0) })
                    .border_2()
                    .border_color(if lit { theme::white(0.9) } else { theme::black(0.0) })
                    .hover(|d| d.bg(theme::white(0.1)))
                    .child(
                        div().flex_none().w(px(64.0)).h(px(64.0)).rounded(px(12.0)).bg(theme::tile_bg()).flex().items_center().justify_center().child(match logo {
                            Some(l) => img(l).w(px(48.0)).h(px(48.0)).object_fit(ObjectFit::Contain).into_any_element(),
                            None => div().text_size(px(14.0)).child(r.name.clone()).into_any_element(),
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(div().text_size(px(19.0)).font_weight(FontWeight::SEMIBOLD).truncate().child(r.now_title.clone()))
                            .child(div().text_size(px(15.0)).text_color(theme::white(0.6)).child(if r.time.is_empty() { r.name.clone() } else { format!("{}  ·  {}", r.name, r.time) }))
                            .when(r.show_bar, |d| d.child(ui::bar(r.progress_pct as f32 / 100.0, px(220.0), px(4.0))))
                            .when(!r.next.is_empty(), |d| d.child(div().text_size(px(14.0)).text_color(theme::white(0.45)).truncate().child(r.next.clone()))),
                    ),
            );
        }
        // The box: the video shows through it; the programme's picture covers it until the picture runs
        let preview = live.state.preview(focused, ui.now_ms);
        let running = self.previewing == Some(focused) && ui.video_state == PlayState::Playing;
        let still = if running { None } else { preview.as_ref().and_then(|p| ui.image(&p.image_url)) };
        let boxed = ui
            .hit("live-box", usize::MAX, 0)
            .w(px(bw))
            .h(px(bh))
            .rounded(px(12.0))
            .overflow_hidden()
            .when(!running, |d| d.bg(theme::tile_bg()))
            .when_some(still, |d, s| d.child(img(s).size_full().object_fit(ObjectFit::Cover)));
        let info = preview.map(|p| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(px(16.0))
                .child(div().text_size(px(15.0)).text_color(theme::white(0.6)).child(p.time_line))
                .child(div().text_size(px(24.0)).font_weight(FontWeight::BOLD).child(p.title))
                .child(div().text_size(px(16.0)).line_height(px(23.0)).text_color(theme::white(0.8)).line_clamp(5).child(p.text))
                .child(div().pt(px(8.0)).text_size(px(14.0)).text_color(theme::white(0.45)).child("Enter eller dobbeltklik: fuld skærm"))
        });
        div()
            .size_full()
            .flex()
            .child(list)
            .child(div().pt(px(16.0)).pl(px(32.0)).w(px(bw + 32.0)).flex().flex_col().child(boxed).when_some(info, |d, i| d.child(i)))
            .into_any_element()
    }
}

/// A channel full screen
pub struct LivePlayerScreen {
    index: usize,
    url: String,
    tried_backup: bool,
    info_until: u64,
    problem: String,
    tuned_at: u64,
    state: PlayState,
    seen: String,
}

impl LivePlayerScreen {
    pub fn new(index: usize) -> LivePlayerScreen {
        LivePlayerScreen { index, url: String::new(), tried_backup: false, info_until: 0, problem: String::new(), tuned_at: 0, state: PlayState::Loading, seen: String::new() }
    }

    fn tune(&mut self, env: &mut Env, index: usize) {
        let Some(c) = env.live.state.channels.get(index).cloned() else { return };
        self.index = index;
        self.url = stream_url(&c);
        self.tried_backup = false;
        self.problem.clear();
        self.tuned_at = env.mono_ms;
        self.info_until = env.mono_ms + INFO_MS;
        eprintln!("bolli-desktop: live {}", c.title);
        if let Err(e) = env.video.tune(&self.url) {
            self.problem = e;
        }
    }
}

impl Screen for LivePlayerScreen {
    fn show(&mut self, env: &mut Env) {
        let i = self.index;
        self.tune(env, i);
    }

    fn update(&mut self, env: &mut Env) -> bool {
        self.state = env.video.state();
        if self.state == PlayState::Failed && self.problem.is_empty() && env.mono_ms.saturating_sub(self.tuned_at) > 800 {
            let backup = env.live.state.channels.get(self.index).map(|c| c.hls_backup.clone()).unwrap_or_default();
            if !self.tried_backup && !backup.is_empty() {
                // The fallback ladder's next rung: DR's backup stream
                eprintln!("bolli-desktop: live: trying the backup stream");
                self.tried_backup = true;
                self.tuned_at = env.mono_ms;
                let _ = env.video.play(&backup, 0.0);
                self.url = backup;
            } else {
                self.problem = "Kanalen kan ikke afspilles lige nu".into();
            }
        }
        let sig = format!("{}|{:?}|{}|{}", env.mono_ms < self.info_until, self.state, self.problem, env.now_ms / 30_000);
        let changed = sig != self.seen;
        self.seen = sig;
        changed
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        match key {
            Key::Up | Key::Down => {
                if let Some(i) = zap_target(env.live, self.index, if key == Key::Up { -1 } else { 1 }, env.now_ms) {
                    self.tune(env, i);
                }
                true
            }
            Key::Enter | Key::Space | Key::Left | Key::Right => {
                self.info_until = env.mono_ms + INFO_MS;
                true
            }
            Key::Back | Key::Delete => false,
        }
    }

    fn typed(&mut self, text: &str, env: &mut Env) -> bool {
        // 1-4: the first four channels
        match text.parse::<usize>() {
            Ok(n) if (1..=CHANNEL_KEYS).contains(&n) && n <= env.live.state.channels.len() => {
                self.tune(env, n - 1);
                true
            }
            _ => false,
        }
    }

    fn click(&mut self, row: usize, _col: usize, _double: bool, env: &mut Env) {
        if row == 1 {
            env.act(Action::Back);
        } else {
            self.info_until = env.mono_ms + INFO_MS;
        }
    }

    fn controls_shown(&self, mono_ms: u64) -> bool {
        mono_ms < self.info_until || !self.problem.is_empty()
    }

    fn remote(&mut self, cmd: Remote, env: &mut Env) -> bool {
        let paused = env.video.state() == PlayState::Paused;
        match cmd {
            Remote::Play | Remote::Pause | Remote::Toggle => {
                let play = match cmd {
                    Remote::Play => true,
                    Remote::Pause => false,
                    _ => paused,
                };
                if let Some(p) = env.video.p() {
                    if play { p.play() } else { p.pause() }
                }
            }
            // Next track: the next channel on air
            Remote::NextTrack => match zap_target(env.live, self.index, 1, env.now_ms) {
                Some(i) => self.tune(env, i),
                None => return false,
            },
            Remote::SkipForward(_) | Remote::SkipBackward(_) => return false,
        }
        self.info_until = env.mono_ms + INFO_MS;
        true
    }

    fn now_playing(&self, live: &Live, now_ms: i64) -> Option<NowPlaying> {
        if !self.problem.is_empty() {
            return None;
        }
        Some(live_now_playing(live, self.index, now_ms, self.state != PlayState::Paused))
    }

    fn mouse_moved(&mut self, env: &mut Env) -> bool {
        let was = env.mono_ms < self.info_until;
        self.info_until = env.mono_ms + INFO_MS;
        !was
    }

    fn video_rect(&self, vw: f32, vh: f32) -> Option<VideoRect> {
        Some(VideoRect { x: 0.0, y: 0.0, w: vw, h: vh })
    }

    fn full_screen(&self) -> bool {
        true
    }

    fn tick_ms(&self) -> u64 {
        500
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        let shown = self.seen.starts_with("true") || !self.problem.is_empty() || self.state != PlayState::Playing;
        let mut root = div().size_full().relative().child(ui.hit("live-picture", 0, 0).absolute().inset_0());
        if shown {
            let live = ui.live;
            let c = live.state.channels.get(self.index).cloned().unwrap_or_default();
            let nn = live.state.now_next(&c, ui.now_ms);
            let (title, time, share) = match nn.now {
                Some(p) => (p.title.clone(), schedules::time_range(p), bolli_core::danish_time::progress(p.start, p.end, ui.now_ms) as f32),
                None => (if c.off_air.is_empty() { c.title.clone() } else { c.off_air.clone() }, String::new(), 0.0),
            };
            let next = nn.next.map(schedules::next_line).unwrap_or_default();
            let logo = ui.image(&schedules::logo_url(&c, 44));
            let state = match self.state {
                PlayState::Loading => "Indlæser …",
                PlayState::Buffering => "Buffer …",
                _ => "",
            };
            let back = ui.hit("live-back", 1, 0).occlude().px(px(16.0)).h(px(36.0)).flex().items_center().rounded(px(18.0)).bg(theme::black(0.5)).text_size(px(16.0)).hover(|d| d.bg(theme::white(0.25))).child("‹ Tilbage");
            root = root.child(div().absolute().top(px(34.0)).left(theme::PAD).child(back));
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .px(theme::PAD)
                    .pt(px(60.0))
                    .pb(px(28.0))
                    .bg(linear_gradient(180.0, linear_color_stop(theme::black(0.0), 0.0), linear_color_stop(theme::black(0.85), 0.5)))
                    .flex()
                    .items_center()
                    .gap(px(22.0))
                    .when_some(logo, |d, l| d.child(img(l).w(px(66.0)).h(px(66.0)).object_fit(ObjectFit::Contain)))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(div().px(px(8.0)).py(px(2.0)).rounded(px(5.0)).bg(theme::live_red()).text_size(px(13.0)).font_weight(FontWeight::BOLD).child("LIVE"))
                                    .child(div().text_size(px(16.0)).text_color(theme::white(0.7)).child(if time.is_empty() { c.title.clone() } else { format!("{}  ·  {}", c.title, time) }))
                                    .child(div().text_size(px(16.0)).text_color(theme::white(0.7)).child(state)),
                            )
                            .child(div().text_size(px(30.0)).font_weight(FontWeight::BOLD).truncate().child(title))
                            .when(nn.now.is_some(), |d| d.child(ui::bar(share, px(ui.vw - 2.0 * theme::PAD_F - 90.0), px(5.0))))
                            .child(
                                div()
                                    .flex()
                                    .text_size(px(15.0))
                                    .text_color(theme::white(0.6))
                                    .child(next)
                                    .child(div().flex_1())
                                    .child(if self.problem.is_empty() { "op/ned: skift kanal  ·  1-4: kanal  ·  Esc: tilbage".to_string() } else { self.problem.clone() }),
                            ),
                    ),
            );
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{live_now_playing, preview_box, zap_target};
    use crate::screens::Live;
    use bolli_core::api::schedules::tests::{iso, sample_channels, sample_schedules};
    use bolli_core::live::state::LiveState;

    #[test]
    fn zapping_skips_channels_off_air_and_wraps() {
        let live = Live { state: LiveState::with(sample_channels(), sample_schedules()), ..Default::default() };
        // The sample's third channel (DRTV Ekstra) has an off-air text and no programme at this time
        let now = iso("2026-12-03T23:30:00Z");
        assert_eq!(zap_target(&live, 0, 1, now), Some(1));
        assert_eq!(zap_target(&live, 1, 1, now), Some(0));
        assert_eq!(zap_target(&live, 0, -1, now), Some(1));
        assert_eq!(zap_target(&Live::default(), 0, 1, now), None);
    }

    #[test]
    fn now_playing_is_the_programme_on_the_channel_live() {
        let live = Live { state: LiveState::with(sample_channels(), sample_schedules()), ..Default::default() };
        let np = live_now_playing(&live, 0, iso("2026-12-03T10:30:00Z"), true);
        assert_eq!((np.title.as_str(), np.programme.as_str(), np.artwork_url.as_str()), ("Sporløs UK", "DR1", "https://x.example/b.jpg"));
        assert!(np.live && np.playing && !np.can_skip && np.duration.is_none());
        assert!(np.has_next, "DR2 is on air");
        // Nothing on: the channel's name and logo
        let off = live_now_playing(&live, 0, iso("2026-12-03T23:30:00Z"), false);
        assert_eq!(off.title, "DR1");
        assert!(off.artwork_url.contains("ResizeImage") && !off.playing);
    }

    #[test]
    fn the_box_sits_right_of_the_list() {
        let (x, y, w, h) = preview_box(1280.0);
        assert_eq!((x + w, y), (1280.0 - 56.0, 80.0));
        assert!((h - w * 9.0 / 16.0).abs() < 0.01);
    }
}
