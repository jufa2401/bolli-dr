//! The window: section menu, tile rows with DR artwork, keyboard + mouse focus, and the live player with its OSD.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::cli::Options;
use crate::dr::{self, Row, Tile};
use crate::nav::{Action, Focus, Key, Nav, Section};
use crate::player::{self, PlayState, Player, PlayerEvent, VideoRect};
use crate::theme;

/// Tiles fetched per row (the spike draws a strip, not a paged row)
const ROW_TILES: usize = 16;
const MAX_ROWS: usize = 10;

/// What a downloaded image is, from its first bytes
pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"\x89PNG") {
        Some(ImageFormat::Png)
    } else {
        None
    }
}

/// Images are downloaded by a few worker threads (GPUI's own HTTP client is a no-op unless the app sets one)
struct ImageLoader {
    jobs: mpsc::Sender<String>,
    done: Arc<Mutex<Vec<(String, Result<Vec<u8>, String>)>>>,
}

impl ImageLoader {
    fn start(workers: usize) -> Self {
        let (tx, rx) = mpsc::channel::<String>();
        let rx = Arc::new(Mutex::new(rx));
        let done = Arc::new(Mutex::new(Vec::new()));
        for _ in 0..workers {
            let (rx, done) = (rx.clone(), done.clone());
            std::thread::spawn(move || {
                loop {
                    let next = rx.lock().map(|r| r.recv());
                    let Ok(Ok(url)) = next else { break };
                    let res = dr::get_bytes(&url);
                    done.lock().unwrap().push((url, res));
                }
            });
        }
        ImageLoader { jobs: tx, done }
    }
}

pub struct BolliApp {
    opts: Options,
    nav: Nav,
    focus: FocusHandle,
    front: Vec<Row>,
    channels: Vec<Tile>,
    status: Option<String>,
    images: HashMap<String, Arc<Image>>,
    requested: HashSet<String>,
    loader: ImageLoader,
    page_scroll: ScrollHandle,
    row_scrolls: Vec<ScrollHandle>,
    player: Option<Box<dyn Player>>,
    playing: Option<Tile>,
    play_state: PlayState,
    play_error: Option<String>,
    stats_line: String,
    started: Instant,
    pending_play: Option<String>,
    _tasks: Vec<Task<()>>,
}

type Loaded = Arc<Mutex<Option<(Result<Vec<Row>, String>, Result<Vec<Tile>, String>)>>>;

impl BolliApp {
    pub fn new(opts: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut nav = Nav::new(opts.section);
        if let Some((r, c)) = opts.focus {
            nav.set_tile(r, c);
        }
        let mut app = BolliApp {
            pending_play: opts.play.clone(),
            opts,
            nav,
            focus,
            front: Vec::new(),
            channels: Vec::new(),
            status: Some("Henter forsiden …".into()),
            images: HashMap::new(),
            requested: HashSet::new(),
            loader: ImageLoader::start(6),
            page_scroll: ScrollHandle::new(),
            row_scrolls: Vec::new(),
            player: None,
            playing: None,
            play_state: PlayState::Loading,
            play_error: None,
            stats_line: String::new(),
            started: Instant::now(),
            _tasks: Vec::new(),
        };

        // Catalog: one background fetch of the front page and the channel list
        // TODO(bolli-core): bolli-core's catalog + schedules replace this
        let loaded: Loaded = Arc::new(Mutex::new(None));
        let slot = loaded.clone();
        std::thread::spawn(move || {
            let r = (dr::fetch_front_page(MAX_ROWS, ROW_TILES), dr::fetch_channels());
            *slot.lock().unwrap() = Some(r);
        });

        // A 100 ms tick on the UI thread: catalog arrival, downloaded images, player events, stats
        app._tasks.push(cx.spawn_in(window, async move |this, cx| {
            let mut last_stats = Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let catalog = loaded.lock().unwrap().take();
                let ok = this.update_in(cx, |app, window, cx| {
                    if let Some((front, channels)) = catalog {
                        app.on_catalog(front, channels, window, cx);
                    }
                    app.drain_images(cx);
                    app.poll_player(cx);
                    if app.opts.stats && last_stats.elapsed() >= Duration::from_secs(5) {
                        last_stats = Instant::now();
                        app.print_stats();
                    }
                    if let Some(q) = app.opts.quit_after
                        && app.started.elapsed() >= Duration::from_secs(q)
                    {
                        app.print_stats();
                        cx.quit();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        }));
        app
    }

    fn on_catalog(&mut self, front: Result<Vec<Row>, String>, channels: Result<Vec<Tile>, String>, window: &mut Window, cx: &mut Context<Self>) {
        let mut errors = Vec::new();
        match front {
            Ok(rows) => self.front = rows,
            Err(e) => errors.push(e),
        }
        match channels {
            Ok(c) => self.channels = c,
            Err(e) => errors.push(e),
        }
        self.status = (!errors.is_empty()).then(|| format!("Kunne ikke hente fra DR: {}", errors.join("; ")));
        eprintln!("bolli-desktop: {} rows, {} channels", self.front.len(), self.channels.len());
        if let Some(want) = self.pending_play.take() {
            let tile = if want.starts_with("http") {
                Some(Tile { id: "url".into(), title: "Video".into(), image: String::new(), path: String::new(), hls: Some(want.clone()) })
            } else {
                self.channels.iter().find(|c| c.title.eq_ignore_ascii_case(&want)).cloned()
            };
            match tile {
                Some(t) => self.start_playback(t, window, cx),
                None => eprintln!("bolli-desktop: --play {want}: no such channel"),
            }
        }
        self.ensure_row_scrolls();
        cx.notify();
    }

    fn ensure_row_scrolls(&mut self) {
        let n = self.rows().len();
        while self.row_scrolls.len() < n {
            self.row_scrolls.push(ScrollHandle::new());
        }
    }

    /// The rows of the current section
    fn rows(&self) -> Vec<(String, &[Tile])> {
        match self.nav.section {
            Section::Forside => self.front.iter().map(|r| (r.title.clone(), r.tiles.as_slice())).collect(),
            Section::Live => vec![("Live TV".to_string(), self.channels.as_slice())],
            _ => Vec::new(),
        }
    }

    fn row_lengths(&self) -> Vec<usize> {
        self.rows().iter().map(|(_, t)| t.len()).collect()
    }

    fn tile_image_url(&self, tile: &Tile) -> Option<String> {
        (!tile.image.is_empty()).then(|| {
            // Physical pixels for a 2x display
            dr::image_url(&tile.image, (theme::TILE_W * 2.0) as u32, (theme::TILE_H * 2.0) as u32, if self.opts.jpg { "jpg" } else { "webp" })
        })
    }

    fn request_image(&mut self, url: &str) {
        if self.requested.insert(url.to_string()) {
            let _ = self.loader.jobs.send(url.to_string());
        }
    }

    fn drain_images(&mut self, cx: &mut Context<Self>) {
        let done: Vec<_> = std::mem::take(&mut *self.loader.done.lock().unwrap());
        if done.is_empty() {
            return;
        }
        for (url, res) in done {
            match res.map_err(|e| e.to_string()).and_then(|b| sniff(&b).map(|f| (f, b)).ok_or_else(|| "unknown image format".into())) {
                Ok((format, bytes)) => {
                    self.images.insert(url, Arc::new(Image::from_bytes(format, bytes)));
                }
                Err(e) => eprintln!("bolli-desktop: image {url}: {e}"),
            }
        }
        cx.notify();
    }

    fn start_playback(&mut self, tile: Tile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = tile.hls.clone() else {
            self.status = Some(format!("{} kan ikke afspilles endnu (kun live i dette skridt)", tile.title));
            cx.notify();
            return;
        };
        if self.player.is_none() {
            match player::create(window) {
                Ok(p) => self.player = Some(p),
                Err(e) => {
                    self.status = Some(format!("Ingen videoafspiller: {e}"));
                    cx.notify();
                    return;
                }
            }
        }
        let p = self.player.as_mut().unwrap();
        eprintln!("bolli-desktop: playing {} {url}", tile.title);
        if let Err(e) = p.load(&url) {
            self.status = Some(e);
        }
        self.playing = Some(tile);
        self.play_state = PlayState::Loading;
        self.play_error = None;
        cx.notify();
    }

    fn stop_playback(&mut self, cx: &mut Context<Self>) {
        // Dropping the player removes its video surface from the window
        self.player = None;
        self.playing = None;
        cx.notify();
    }

    fn poll_player(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.player.as_mut() else { return };
        let mut changed = false;
        for ev in p.poll_events() {
            eprintln!("bolli-desktop: player {ev:?} at {:.1}s", self.started.elapsed().as_secs_f32());
            match ev {
                PlayerEvent::State(s) => self.play_state = s,
                PlayerEvent::Error(e) => self.play_error = Some(e),
            }
            changed = true;
        }
        let line = p.stats().line();
        if line != self.stats_line {
            self.stats_line = line;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn print_stats(&self) {
        if let Some(p) = &self.player {
            eprintln!(
                "bolli-desktop: stats t={:.0}s state={:?} pos={:?} {}",
                self.started.elapsed().as_secs_f32(),
                p.state(),
                p.position().map(|x| (x * 10.0).round() / 10.0),
                p.stats().line()
            );
        }
    }

    fn open(&mut self, row: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tile = self.rows().get(row).and_then(|(_, t)| t.get(col)).cloned();
        if let Some(t) = tile {
            self.start_playback(t, window, cx);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let name = ev.keystroke.key.as_str();
        if name == "f" {
            window.toggle_fullscreen();
            return;
        }
        if name == "q" && ev.keystroke.modifiers.platform {
            cx.quit();
            return;
        }
        let Some(key) = Key::from_name(name) else { return };
        if self.playing.is_some() {
            match key {
                Key::Back => self.stop_playback(cx),
                Key::Space | Key::Enter => {
                    if let Some(p) = self.player.as_mut() {
                        p.toggle();
                    }
                }
                // On demand: 10 s back/forward (live has no duration)
                Key::Left | Key::Right => {
                    if let Some(p) = self.player.as_mut()
                        && p.duration().is_some()
                        && let Some(pos) = p.position()
                    {
                        p.seek(pos + if key == Key::Left { -10.0 } else { 10.0 });
                    }
                }
                _ => {}
            }
            return;
        }
        let rows = self.row_lengths();
        match self.nav.key(key, &rows) {
            Action::None | Action::TogglePause => {}
            Action::Back => {}
            Action::Moved => self.scroll_to_focus(),
            Action::Section(s) => {
                self.nav.set_section(s);
                self.ensure_row_scrolls();
            }
            Action::Open { row, col } => self.open(row, col, window, cx),
        }
        cx.notify();
    }

    fn scroll_to_focus(&mut self) {
        if let Focus::Tile { row, col } = self.nav.focus {
            self.page_scroll.scroll_to_item(row);
            if let Some(h) = self.row_scrolls.get(row) {
                h.scroll_to_item(col);
            }
        }
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let menu_focused = self.nav.focus == Focus::Menu;
        div()
            .h(theme::MENU_H)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .children(Section::ALL.into_iter().map(|s| {
                let current = s == self.nav.section;
                let lit = current && menu_focused;
                div()
                    .id(SharedString::from(format!("menu-{}", s.index())))
                    .px(px(20.0))
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .rounded(px(18.0))
                    .text_size(theme::MENU_TEXT)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if lit { theme::black(1.0) } else if current { theme::white(1.0) } else { theme::white(0.6) })
                    .when(lit, |d| d.bg(theme::white(1.0)))
                    .when(current && !lit, |d| d.bg(theme::white(0.12)))
                    .hover(|d| d.bg(theme::white(0.2)))
                    .cursor_pointer()
                    .child(s.label())
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.nav.set_section(s);
                        app.ensure_row_scrolls();
                        cx.notify();
                    }))
            }))
    }

    fn render_tile(&mut self, tile: &Tile, row: usize, col: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let focused = self.nav.focus == (Focus::Tile { row, col });
        let url = self.tile_image_url(tile);
        let image = url.as_ref().and_then(|u| self.images.get(u).cloned());
        if let Some(u) = &url {
            self.request_image(u);
        }
        let frame = div()
            .w(px(theme::TILE_W))
            .h(px(theme::TILE_H))
            .rounded(theme::TILE_RADIUS)
            .overflow_hidden()
            .bg(theme::tile_bg())
            .when_some(image, |d, img_src| d.child(img(img_src).size_full().object_fit(ObjectFit::Cover)));
        // The ring sits outside the image (the web app's box-shadow), so it shows on light artwork too
        let ringed = div()
            .p(theme::RING)
            .rounded(theme::TILE_RADIUS + theme::RING)
            .bg(if focused { theme::white(0.9) } else { theme::black(0.0) })
            .child(frame);
        div()
            .id(SharedString::from(format!("tile-{row}-{col}")))
            .flex_none()
            .w(px(theme::TILE_W) + theme::RING * 2.0)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .cursor_pointer()
            .child(ringed)
            .child(
                div()
                    .px(theme::RING)
                    .text_size(theme::TILE_TITLE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::white(if focused { 1.0 } else { 0.6 }))
                    .truncate()
                    .child(tile.title.clone()),
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                app.nav.set_tile(row, col);
                app.open(row, col, window, cx);
            }))
            .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                if *hovered {
                    app.nav.set_tile(row, col);
                    cx.notify();
                }
            }))
    }

    fn render_browser(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<(String, Vec<Tile>)> = self.rows().into_iter().map(|(t, tiles)| (t, tiles.to_vec())).collect();
        self.ensure_row_scrolls();
        let active_row = match self.nav.focus {
            Focus::Tile { row, .. } => Some(row),
            Focus::Menu => None,
        };
        let mut page = div().id("page").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.page_scroll).flex().flex_col().gap(px(28.0)).pb(px(40.0));
        if rows.is_empty() {
            let text = match self.nav.section {
                Section::Forside | Section::Live if self.status.is_some() => self.status.clone().unwrap_or_default(),
                s => format!("{} kommer, når bolli-core er klar.", s.label()),
            };
            page = page.child(div().pl(theme::PAD).pt(px(32.0)).text_size(px(19.0)).text_color(theme::white(0.6)).child(text));
        }
        for (r, (title, tiles)) in rows.iter().enumerate() {
            let strip_tiles: Vec<AnyElement> = tiles.iter().enumerate().map(|(c, t)| self.render_tile(t, r, c, cx).into_any_element()).collect();
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .pl(theme::PAD)
                            .text_size(theme::ROW_TITLE)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::white(if active_row == Some(r) { 1.0 } else { 0.75 }))
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("strip-{r}")))
                            .overflow_x_scroll()
                            .track_scroll(&self.row_scrolls[r])
                            .flex()
                            .gap(theme::TILE_GAP)
                            .px(theme::PAD)
                            .py(px(4.0))
                            .children(strip_tiles),
                    ),
            );
        }
        div()
            .size_full()
            .bg(theme::bg())
            .flex()
            .flex_col()
            .child(self.render_menu(cx))
            .when_some(self.status.clone().filter(|_| !rows.is_empty()), |d, s| {
                d.child(div().pl(theme::PAD).pb(px(8.0)).text_size(px(16.0)).text_color(theme::white(0.6)).child(s))
            })
            .child(page)
            .into_any_element()
    }

    /// The player: no background here, so the video under the window shows through; the OSD and a subtitle line
    /// are drawn over it by GPUI
    fn render_player(&mut self, window: &mut Window) -> AnyElement {
        let vs = window.viewport_size();
        if let Some(p) = self.player.as_mut() {
            p.set_video_rect(VideoRect { x: 0.0, y: 0.0, w: f32::from(vs.width), h: f32::from(vs.height) });
        }
        let title = self.playing.as_ref().map(|t| t.title.clone()).unwrap_or_default();
        // Live has no duration; on demand shows its time instead of the LIVE pill
        let times = self.player.as_ref().and_then(|p| Some((p.position()?, p.duration()?)));
        let clock = |s: f64| format!("{}:{:02}", (s / 60.0) as u64, (s % 60.0) as u64);
        let state = match (&self.play_error, self.play_state) {
            (Some(e), _) => format!("Fejl: {e}"),
            (None, PlayState::Loading) => "Indlæser …".into(),
            (None, PlayState::Buffering) => "Buffer …".into(),
            (None, PlayState::Paused) => "Pause".into(),
            (None, PlayState::Playing) => "Afspiller".into(),
            (None, PlayState::Ended) => "Slut".into(),
            (None, PlayState::Failed) => "Fejl".into(),
        };
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .px(theme::PAD)
                    .pt(px(36.0))
                    .pb(px(28.0))
                    .bg(theme::black(0.55))
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .when(times.is_none(), |d| {
                        d.child(div().px(px(10.0)).py(px(3.0)).rounded(px(6.0)).bg(theme::live_red()).text_size(px(15.0)).font_weight(FontWeight::BOLD).text_color(theme::white(1.0)).child("LIVE"))
                    })
                    .child(div().text_size(px(30.0)).font_weight(FontWeight::BOLD).text_color(theme::white(1.0)).child(title))
                    .when_some(times, |d, (pos, dur)| d.child(div().text_size(px(17.0)).text_color(theme::white(0.75)).child(format!("{} / {}", clock(pos), clock(dur)))))
                    .child(div().text_size(px(17.0)).text_color(theme::white(0.75)).child(state))
                    .child(div().flex_1())
                    .child(div().text_size(px(14.0)).text_color(theme::white(0.6)).child(self.stats_line.clone())),
            )
            .child(
                div().absolute().bottom(px(64.0)).left_0().right_0().flex().justify_center().child(
                    div()
                        .px(px(14.0))
                        .py(px(4.0))
                        .bg(theme::black(0.6))
                        .text_size(theme::SUBTITLE)
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::white(1.0))
                        .child("Undertekster tegnes af appen oven på videoen"),
                ),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(20.0))
                    .right(theme::PAD)
                    .text_size(px(14.0))
                    .text_color(theme::white(0.6))
                    .child("Esc: tilbage · Mellemrum: pause · F: fuld skærm"),
            )
            .into_any_element()
    }
}

impl Render for BolliApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.playing.is_some() { self.render_player(window) } else { self.render_browser(cx) };
        div()
            .id("bolli")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, ev: &KeyDownEvent, window, cx| app.on_key(ev, window, cx)))
            .text_color(theme::white(1.0))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's glob export has its own `test` attribute
    use super::sniff;
    use gpui_kit::ImageFormat;

    #[test]
    fn sniffs_image_formats() {
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(ImageFormat::Webp));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(ImageFormat::Jpeg));
        assert_eq!(sniff(b"\x89PNG\r\n"), Some(ImageFormat::Png));
        assert_eq!(sniff(b"<html>"), None);
    }
}
