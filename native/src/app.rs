//! The app shell (src/dr/main.ts): the menu, the sections (built on first visit, alive while hidden), the stack of
//! pushed screens over the current section, the focus between menu and screen, and the live data and stream
//! (`views/livehub.rs`): the Live section and the guide play the focused channel small as their preview, the
//! full-screen live player (number keys, OK on a channel) plays it large; the shell stops the stream when none of
//! them is in front. Back pops a pushed screen, then returns to Forside, then exits.

use crate::api::catalog::{Item, opens_detail};
use crate::dr::{self, Channel};
use crate::jobs::{self, Jobs, Pending};
use crate::media::Media;
use crate::net::Net;
use crate::sdl::{self, Event, Img, Rect, Sdl, Ttf};
use crate::ui::gfx::{Gfx, rect, rgba};
use crate::ui::images::Images;
use crate::ui::menu::{Menu, MenuKey, Section, unix_ms};
use crate::ui::theme::*;
use crate::ui::view::{Action, Ctx, Key, LiveState, View};
use crate::views::{
    detail::DetailView, grid::GridView, guide::GuideView, live::LiveView, live_player::LivePlayerView, livehub::{Hub, LiveHub}, page::PageView,
    player::VodPlayerView, soon::SoonView,
};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::Arc;
use std::time::{Duration, Instant};

const APP_ID: &str = "org.bolli.dr.native";
/// Texture memory for artwork (the TV has some 300-600 MB free; a 1080p banner is 6.5 MB, a tile 0.3 MB)
const IMAGE_CAP: usize = 64 * 1024 * 1024;
/// A section not built yet (and Live, which starts a stream) is switched to once the menu rests on it this long
const SECTION_WAIT: Duration = Duration::from_millis(250);
/// A held arrow repeats faster than the TV draws: repeats sooner than this after the last one are dropped
const REPEAT_GAP: Duration = Duration::from_millis(80);
/// Number keys 1-4: the live channels in list order; 5: the Live section
const CHANNEL_KEYS: u8 = 4;
const LIVE_KEY: u8 = 5;
const TOAST_FOR: Duration = Duration::from_millis(3500);
/// A live event's channel opens this long before it starts
const EVENT_EARLY_MS: i64 = 15 * 60 * 1000;

const SECTIONS: [(&str, &str); 6] =
    [("forside", "Forside"), ("live", "Live"), ("guide", "Guide"), ("soeg", "Søg"), ("konto", "Konto"), ("indstillinger", "Indstillinger")];

/// What views draw and work with, owned by the loop (separate from the App so a view can borrow both)
pub struct Env {
    pub gfx: Gfx,
    pub images: Images,
    pub jobs: Jobs,
    pub actions: Vec<Action>,
    pub redraw_until: Instant,
}

macro_rules! ctx {
    ($env:expr, $live:expr) => {
        &mut Ctx {
            gfx: &mut $env.gfx,
            images: &mut $env.images,
            jobs: &$env.jobs,
            live: $live,
            now: Instant::now(),
            actions: &mut $env.actions,
            redraw_until: &mut $env.redraw_until,
        }
    };
}

/// The screen in front: the top of the stack, else the current section (always built by switch_section)
fn top_of<'a>(
    stack: &'a mut [Box<dyn View>],
    sections: &'a mut HashMap<&'static str, Box<dyn View>>,
    current: &'static str,
) -> &'a mut Box<dyn View> {
    match stack.last_mut() {
        Some(v) => v,
        None => sections.get_mut(current).expect("current section built"),
    }
}

pub struct App {
    sections: HashMap<&'static str, Box<dyn View>>,
    current: &'static str,
    stack: Vec<Box<dyn View>>,
    menu: Menu,
    menu_focused: bool,
    pending_section: Option<(&'static str, Instant)>,
    live: LiveState,
    channels: Pending<Vec<Channel>>,
    media: Media,
    /// The live data and the stream, shared by the Live section, the guide and the full-screen player
    hub: Hub,
    toast: Option<(String, Instant)>,
    quit: bool,
}

impl App {
    fn new(env: &mut Env, media: Media) -> App {
        let sections = SECTIONS.iter().map(|&(id, label)| Section { id, label }).collect();
        let channels = env.jobs.run(|net: &Net| dr::channels(net));
        let mut app = App {
            sections: HashMap::new(),
            current: "forside",
            stack: Vec::new(),
            menu: Menu::new(sections, icon_url()),
            // A fresh start has the focus on "Forside" in the menu
            menu_focused: true,
            pending_section: None,
            live: LiveState::default(),
            channels,
            media,
            hub: LiveHub::shared(Some(crate::api::store::global())),
            toast: None,
            quit: false,
        };
        app.live.media = Some(app.media.handle());
        app.switch_section(env, "forside");
        app.update_menu();
        app
    }

    fn section(&mut self, id: &'static str) -> &mut Box<dyn View> {
        let hub = self.hub.clone();
        self.sections.entry(id).or_insert_with(|| -> Box<dyn View> {
            match id {
                "forside" => Box::new(PageView::new("/", "")),
                "live" => Box::new(LiveView::new(hub)),
                "guide" => Box::new(GuideView::new(hub)),
                "soeg" => Box::new(SoonView::new("Søg")),
                "konto" => Box::new(SoonView::new("Konto")),
                _ => Box::new(SoonView::new("Indstillinger")),
            }
        })
    }

    fn top(&mut self) -> &mut Box<dyn View> {
        top_of(&mut self.stack, &mut self.sections, self.current)
    }

    /// The stream belongs to the Live section and the guide (their preview) and to the full-screen live player;
    /// when none of them is in front it is stopped. A player view that starts something in `show()` (the on-demand
    /// player) is not stopped by this: it runs before the new view shows. `handoff`: the full-screen player is
    /// about to take the preview's stream, which goes on.
    fn sync_video(&mut self) {
        let live_front = self.stack.is_empty() && (self.current == "live" || self.current == "guide");
        let cmd = {
            let mut hub = self.hub.borrow_mut();
            if live_front || hub.player_open || hub.handoff {
                return;
            }
            hub.release()
        };
        if let Some(cmd) = cmd {
            crate::log("live left: stop");
            self.media.send(cmd);
        }
    }

    fn switch_section(&mut self, env: &mut Env, id: &'static str) {
        self.pending_section = None;
        self.clear_stack(env);
        if let Some(v) = self.sections.get_mut(self.current) {
            v.hide(ctx!(env, &self.live));
        }
        self.current = id;
        self.menu.select(id);
        self.section(id);
        if let Some(v) = self.sections.get_mut(id) {
            v.show(ctx!(env, &self.live));
        }
        self.sync_video();
    }

    /// From the menu: a section that exists switches at once; a new one (and Live, which starts a stream) waits
    /// until the menu rests on it, so running over the tabs builds and plays nothing on the way
    fn pick_section(&mut self, env: &mut Env, id: &'static str) {
        if self.sections.contains_key(id) && id != "live" {
            self.switch_section(env, id);
        } else {
            self.pending_section = Some((id, Instant::now() + SECTION_WAIT));
        }
    }

    fn leave_menu(&mut self, env: &mut Env) {
        self.menu_focused = false;
        if let Some((id, _)) = self.pending_section.take() {
            self.switch_section(env, id);
        }
    }

    /// A screen on top; the menu cannot keep the focus under it. Live stops (sync_video) before the new screen
    /// shows, so a player starting in show() is not stopped by it
    fn push(&mut self, env: &mut Env, view: Box<dyn View>) {
        self.leave_menu(env);
        {
            let live = &self.live;
            if let Some(top) = self.stack.last_mut() {
                top.hide(ctx!(env, live));
            } else if let Some(v) = self.sections.get_mut(self.current) {
                v.hide(ctx!(env, live));
            }
        }
        self.stack.push(view);
        self.sync_video();
        let live = &self.live;
        if let Some(top) = self.stack.last_mut() {
            top.show(ctx!(env, live));
        }
    }

    fn pop_view(&mut self, env: &mut Env) {
        if let Some(mut v) = self.stack.pop() {
            v.hide(ctx!(env, &self.live));
        }
    }

    fn clear_stack(&mut self, env: &mut Env) {
        while !self.stack.is_empty() {
            self.pop_view(env);
        }
    }

    fn back(&mut self, env: &mut Env) {
        if !self.stack.is_empty() {
            self.pop_view(env);
            top_of(&mut self.stack, &mut self.sections, self.current).show(ctx!(env, &self.live));
            self.sync_video();
        } else if self.current != "forside" {
            self.switch_section(env, "forside");
        } else {
            self.quit = true;
        }
    }

    /// Runs after every key: pushed screens hide the menu; sections hide it while focus is down in their content
    fn update_menu(&mut self) {
        let focused = self.menu_focused;
        let stacked = !self.stack.is_empty();
        let hidden = {
            let v = self.top();
            v.set_focused(!focused);
            v.menu_hidden()
        };
        self.menu.set_focused(focused);
        self.menu.set_hidden(!focused && (stacked || hidden));
    }

    fn key(&mut self, env: &mut Env, key: Key) {
        self.route(env, key);
        self.update_menu();
        env.redraw_until = env.redraw_until.max(Instant::now() + Duration::from_millis(400));
    }

    fn route(&mut self, env: &mut Env, key: Key) {
        if self.menu_focused {
            match self.menu.key(key) {
                MenuKey::Select(id) => self.pick_section(env, id),
                MenuKey::Leave => self.leave_menu(env),
                MenuKey::Used => {}
                MenuKey::Unused => {
                    if key == Key::Back {
                        self.leave_menu(env);
                    } else {
                        self.number_key(env, key);
                    }
                }
            }
            return;
        }
        let stacked = !self.stack.is_empty();
        let (view, live) = (top_of(&mut self.stack, &mut self.sections, self.current), &self.live);
        if key == Key::Ok && view.retry(ctx!(env, live)) {
            return;
        }
        if view.key(ctx!(env, live), key) {
            return;
        }
        if key == Key::Up && !stacked && view.at_top() {
            self.menu_focused = true;
            return;
        }
        if key == Key::Back {
            self.back(env);
            return;
        }
        self.number_key(env, key);
    }

    /// 1-4 a live channel in list order, 5 the Live section (main.ts numberKey)
    fn number_key(&mut self, env: &mut Env, key: Key) {
        let Key::Digit(n) = key else { return };
        if (1..=CHANNEL_KEYS).contains(&n) && (n as usize) <= self.live.channels.len() {
            self.open_live(env, Some(n as usize - 1));
        } else if n == LIVE_KEY {
            self.open_live(env, None);
        }
    }

    /// A channel number key, a channel tile: that channel full screen over what is in front (main.ts openPlayer);
    /// None (key 5): the Live section, where the channel playing goes on as the preview
    fn open_live(&mut self, env: &mut Env, channel: Option<usize>) {
        self.menu_focused = false;
        match channel {
            Some(i) => {
                // A player in front (a title on demand, another channel) is left first
                if self.stack.last().is_some_and(|v| v.transparent()) {
                    self.pop_view(env);
                    top_of(&mut self.stack, &mut self.sections, self.current).show(ctx!(env, &self.live));
                }
                self.hub.borrow_mut().handoff = true;
                let view = LivePlayerView::new(self.hub.clone(), i);
                self.push(env, Box::new(view));
            }
            None => {
                if self.current != "live" || !self.stack.is_empty() {
                    self.switch_section(env, "live");
                }
                self.sync_video();
            }
        }
    }

    fn channel_index(&self, id: &str) -> Option<usize> {
        self.live.channels.iter().position(|c| c.id == id)
    }

    /// OK on a tile (main.ts openItem)
    fn open_item(&mut self, env: &mut Env, item: Item) {
        if let Some(row) = item.list {
            self.push(env, Box::new(GridView::new(*row)));
        } else if item.kind == "channel" || item.path.starts_with("/kanal/") {
            let src = if item.path.is_empty() { &item.id } else { &item.path };
            let id: String = src.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
            match self.channel_index(&id) {
                Some(i) => self.open_live(env, Some(i)),
                None => self.show_toast("Kanalen findes ikke i listen over live-kanaler."),
            }
        } else if let Some(e) = &item.event {
            let now = unix_ms();
            if now >= e.start - EVENT_EARLY_MS && now < e.end {
                match self.channel_index(&e.channel_id) {
                    Some(i) => self.open_live(env, Some(i)),
                    None => self.show_toast(&format!("\"{}\" sendes nu, men kanalen findes ikke i listen over live-kanaler.", item.title)),
                }
            } else if now >= e.end && !e.vod_id.is_empty() {
                // Over: the recording
                let vod = Item {
                    id: e.vod_id.clone(),
                    kind: "program".into(),
                    title: item.title.clone(),
                    description: item.description.clone(),
                    images: item.images.clone(),
                    ..Default::default()
                };
                self.push(env, Box::new(VodPlayerView::new(vod, Vec::new())));
            } else if now >= e.end {
                self.show_toast(&format!("\"{}\" er slut, og DR har ikke lagt den ud endnu.", item.title));
            } else {
                self.show_toast("Programsider kommer snart.");
            }
        } else if item.kind == "link" {
            self.push(env, Box::new(PageView::new(&item.path, &item.title)));
        } else if opens_detail(&item) {
            // A page already in front (the player's "Gå til programsiden" from the page it was started on) is not opened twice
            if self.top().path() != Some(item.path.as_str()) {
                self.push(env, Box::new(DetailView::new(&item.path)));
            }
        }
    }

    fn show_toast(&mut self, text: &str) {
        self.toast = Some((text.to_string(), Instant::now() + TOAST_FOR));
    }

    fn act(&mut self, env: &mut Env) {
        while !env.actions.is_empty() {
            for a in std::mem::take(&mut env.actions) {
                match a {
                    Action::Open(item) => self.open_item(env, item),
                    Action::Push(v) => self.push(env, v),
                    Action::Back => self.back(env),
                    Action::Zap(i) => self.open_live(env, Some(i)),
                    Action::Toast(t) => self.show_toast(&t),
                }
            }
            self.update_menu();
            env.redraw_until = env.redraw_until.max(Instant::now() + Duration::from_millis(400));
        }
    }

    fn update(&mut self, env: &mut Env) {
        match self.channels.poll() {
            Some(Ok(c)) => {
                crate::log(&format!("channels: {}", c.iter().map(|c| c.title.as_str()).collect::<Vec<_>>().join(", ")));
                self.live.channels = c;
                self.sync_video();
                env.redraw_until = Instant::now() + Duration::from_millis(200);
            }
            Some(Err(e)) => {
                crate::log(&format!("channels: {e}"));
                self.live.error = e;
            }
            None => {}
        }
        self.live.status = self.media.status();
        {
            let hub = self.hub.clone();
            hub.borrow_mut().update(ctx!(env, &self.live));
        }
        if let Some((id, at)) = self.pending_section {
            if Instant::now() >= at {
                self.switch_section(env, id);
                self.update_menu();
            }
        }
        top_of(&mut self.stack, &mut self.sections, self.current).update(ctx!(env, &self.live));
        self.act(env);
        if self.toast.as_ref().is_some_and(|(_, until)| Instant::now() >= *until) {
            self.toast = None;
            env.redraw_until = Instant::now() + Duration::from_millis(50);
        }
    }

    fn draw(&mut self, env: &mut Env) {
        let (view, live) = (top_of(&mut self.stack, &mut self.sections, self.current), &self.live);
        let transparent = view.transparent();
        env.gfx.begin(if transparent { rgba(0, 0, 0, 0) } else { BG });
        env.images.begin_frame();
        view.draw(ctx!(env, live));
        if transparent && self.menu_focused {
            // The menu over the picture: a shade so it reads
            env.gfx.gradient_v(rect(0, 0, W, 200), rgba(0, 0, 0, 255), 0.7, 0.0);
        }
        self.menu.draw(ctx!(env, live), unix_ms());
        if let Some((text, _)) = &self.toast {
            let w = 1080;
            let lines = env.gfx.wrap(F_TOAST, text, w - 84, 3);
            let h = 48 + lines.len() as i32 * 40;
            let r = rect((W - w) / 2, H - 72 - h, w, h);
            env.gfx.round_fill(r, 24, rgba(40, 40, 46, 230));
            for (k, l) in lines.iter().enumerate() {
                let lw = env.gfx.measure(F_TOAST, l);
                env.gfx.text_in(F_TOAST, l, r.x + (w - lw) / 2, r.y + 24 + k as i32 * 40, 40, rgba(255, 255, 255, 255));
            }
        }
        env.gfx.present();
    }
}

/// The app's icon next to its binary (<app dir>/bin/bolli-native), as the menu's logo
fn icon_url() -> String {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent()?.parent().map(|d| d.to_path_buf()));
    dir.map(|d| format!("file://{}/icon-bolli-80.png", d.display())).unwrap_or_default()
}

pub fn run() -> Result<(), String> {
    let sdl = Arc::new(Sdl::load("libSDL2-2.0.so.0")?);
    let ttf = Ttf::load("libSDL2_ttf-2.0.so.0")?;
    let img = Arc::new(Img::load("libSDL2_image-2.0.so.0")?);
    // The app takes the remote's Back itself (LG's SDL; otherwise webOS closes the app on Back)
    sdl.hint("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true");
    sdl.hint("SDL_WEBOS_CURSOR_SLEEP_TIME", "1000");
    // Linear filtering: scaled artwork (the focus lift) stays smooth
    sdl.hint("SDL_RENDER_SCALE_QUALITY", "1");
    unsafe {
        if (sdl.init)(sdl::INIT_VIDEO | sdl::INIT_EVENTS) != 0 {
            return Err(format!("SDL_Init: {}", sdl.error()));
        }
        if (ttf.init)() != 0 {
            return Err("TTF_Init failed".into());
        }
        let got = (img.init)(sdl::IMG_INIT_JPG | sdl::IMG_INIT_PNG);
        crate::log(&format!("IMG_Init: {got:#x}"));
    }
    let title = CString::new("Bolli DR").unwrap();
    let win = unsafe { (sdl.create_window)(title.as_ptr(), 0, 0, W, H, sdl::WINDOW_FULLSCREEN) };
    if win.is_null() {
        return Err(format!("SDL_CreateWindow: {}", sdl.error()));
    }
    let ren = unsafe { (sdl.create_renderer)(win, -1, sdl::RENDERER_ACCELERATED | sdl::RENDERER_PRESENTVSYNC) };
    if ren.is_null() {
        return Err(format!("SDL_CreateRenderer: {}", sdl.error()));
    }
    let net = Net::new();
    let mut env = Env {
        gfx: Gfx::new(sdl.clone(), ttf, ren),
        images: Images::new(sdl.clone(), img, ren, net.clone(), IMAGE_CAP),
        jobs: Jobs::new(net.clone(), 4),
        actions: Vec::new(),
        redraw_until: Instant::now() + Duration::from_secs(1),
    };
    // A first frame at once
    env.gfx.begin(BG);
    env.gfx.present();
    crate::log("first frame");

    // The video window the media server draws into, full screen under this surface
    let window_id = unsafe {
        let p = (sdl.create_exported_window)(0);
        if p.is_null() {
            return Err(format!("SDL_webOSCreateExportedWindow: {}", sdl.error()));
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    };
    let full = Rect { x: 0, y: 0, w: W, h: H };
    let window_cstr = CString::new(window_id.clone()).unwrap();
    let placed = unsafe { (sdl.set_exported_window)(window_cstr.as_ptr(), &full, &full) };
    crate::log(&format!("video window {window_id} placed: {placed}"));
    let media = Media::spawn(APP_ID.to_string(), window_id, net);
    let mut app = App::new(&mut env, media);

    let mut last_key = Instant::now() - Duration::from_secs(1);
    let mut minute = unix_ms() / 60_000;
    let mut frames = 0u64;
    // Where the video window shows (a view asks with `LiveState::video`: the Live preview box; zero = full screen)
    let mut video_at = [0i32; 4];
    while !app.quit {
        let mut ev = Event([0; 56]);
        let idle = Instant::now() >= env.redraw_until;
        let mut got = if idle {
            unsafe { (sdl.wait_event_timeout)(&mut ev, 50) }
        } else {
            unsafe { (sdl.poll_event)(&mut ev) }
        };
        while got != 0 {
            match ev.kind() {
                sdl::QUIT => app.quit = true,
                sdl::KEYDOWN => {
                    let key = Key::from_sdl(ev.scancode(), ev.keycode());
                    if !(ev.repeat() && last_key.elapsed() < REPEAT_GAP) {
                        last_key = Instant::now();
                        crate::log(&format!("key {key:?} ({})", ev.scancode()));
                        app.key(&mut env, key);
                        app.act(&mut env);
                    }
                }
                _ => {}
            }
            got = unsafe { (sdl.poll_event)(&mut ev) };
        }
        app.update(&mut env);
        let want = app.live.video.get();
        if want != video_at {
            video_at = want;
            let dst = if want == [0; 4] { full } else { Rect { x: want[0], y: want[1], w: want[2], h: want[3] } };
            let ok = unsafe { (sdl.set_exported_window)(window_cstr.as_ptr(), &full, &dst) };
            crate::log(&format!("video window {} {} {} {}: {ok}", dst.x, dst.y, dst.w, dst.h));
        }
        let busy = env.images.pump();
        let woke = jobs::take_wake();
        let now_minute = unix_ms() / 60_000;
        if busy || woke || now_minute != minute || Instant::now() < env.redraw_until {
            minute = now_minute;
            app.draw(&mut env);
            frames += 1;
            if frames % 600 == 0 {
                crate::log(&format!("frames {frames}, images {} ({} MB)", env.images.loaded, env.images.bytes() / 1_048_576));
            }
        }
    }
    crate::log("leaving");
    drop(app);
    unsafe {
        (sdl.destroy_renderer)(ren);
        (sdl.destroy_window)(win);
        (sdl.quit)();
    }
    Ok(())
}
