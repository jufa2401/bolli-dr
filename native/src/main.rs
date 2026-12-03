//! Bolli DR native: DR's live channels from Rust. The TV's media server plays the stream into an exported video
//! window under the app's surface (media.rs); the surface is transparent but for the overlay (channel, status),
//! drawn with LG's own font. player.rs (frames fed to NDL DirectMedia by the app) is kept as the fallback: its
//! low-delay decoder shows DR's B-frame video choppily.
//!
//! Remote (SDL scancodes measured on the CX): Up/CH+ next channel, Down/CH- previous, 1-9 a channel, OK shows the
//! bar, Back leaves.

mod aac;
#[allow(dead_code)]
mod api;
#[allow(dead_code)]
mod danish_time;
mod dr;
mod hls;
#[allow(dead_code)]
mod live;
mod luna;
mod media;
#[allow(dead_code)]
mod ndl;
mod net;
#[allow(dead_code)]
mod player;
mod sdl;
mod ts;

use media::{Cmd, Media};
use sdl::{Color, Event, Rect, Sdl, Text, Ttf};
use std::ffi::{CString, c_void};
use std::io::Write;
use std::time::{Duration, Instant};

const LOG: &str = "/tmp/bolli-native.log";
const FONT: &str = "/usr/share/fonts/LG_Smart_UI-Regular.ttf";
const FONT_BOLD: &str = "/usr/share/fonts/LG_Smart_UI-SemiBold.ttf";
const APP_ID: &str = "org.bolli.dr.native";

mod key {
    pub const OK: i32 = 40;
    pub const RIGHT: i32 = 79;
    pub const LEFT: i32 = 80;
    pub const DOWN: i32 = 81;
    pub const UP: i32 = 82;
    pub const PAGE_UP: i32 = 75;
    pub const PAGE_DOWN: i32 = 78;
    pub const NUM_1: i32 = 30;
    pub const NUM_9: i32 = 38;
    pub const BACK: i32 = 482;
    pub const RED: i32 = 486;
    pub const GREEN: i32 = 487;
    pub const YELLOW: i32 = 488;
    pub const BLUE: i32 = 489;
    pub const ESCAPE: i32 = 41;
}

/// How long the channel bar stays after a zap or OK
const BAR_FOR: Duration = Duration::from_secs(5);

pub fn log(line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = writeln!(f, "{:>8.3} {line}", started().elapsed().as_secs_f64());
    }
}

fn started() -> &'static Instant {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now)
}

fn main() {
    started();
    // --probe: load the TV's libraries and every symbol, no window (a check over SSH that disturbs nothing)
    if std::env::args().any(|a| a == "--probe") {
        let r = Sdl::load("libSDL2-2.0.so.0")
            .and_then(|_| Ttf::load("libSDL2_ttf-2.0.so.0"))
            .and_then(|_| ndl::Ndl::load());
        println!("{}", match r {
            Ok(_) => "probe ok: SDL2, SDL2_ttf, NDL DirectMedia".to_string(),
            Err(e) => format!("probe failed: {e}"),
        });
        // --probe-net: DR's channels over HTTPS from the TV
        if std::env::args().any(|a| a == "--probe-net") {
            match dr::channels(&net::Net::new()) {
                Ok(c) => println!("channels: {}", c.iter().map(|c| c.title.as_str()).collect::<Vec<_>>().join(", ")),
                Err(e) => println!("channels failed: {e}"),
            }
        }
        return;
    }
    let _ = std::fs::remove_file(LOG);
    log(&format!("start {} APPID={:?}", env!("CARGO_PKG_VERSION"), std::env::var("APPID").ok()));
    if let Err(e) = run() {
        log(&format!("error: {e}"));
        std::process::exit(1);
    }
    log("exit");
}

/// A line of text kept as a texture until it changes
struct Label {
    text: String,
    tex: Option<Text>,
}

impl Label {
    fn new() -> Label {
        Label { text: String::new(), tex: None }
    }

    fn set(&mut self, sdl: &Sdl, ttf: &Ttf, ren: *mut c_void, font: *mut c_void, s: &str, color: Color) {
        if self.text == s && self.tex.is_some() {
            return;
        }
        if let Some(t) = self.tex.take() {
            t.free(sdl);
        }
        self.text = s.to_string();
        if !s.is_empty() {
            self.tex = Text::new(sdl, ttf, ren, font, s, color);
        }
    }

    fn draw(&self, sdl: &Sdl, ren: *mut c_void, x: i32, y: i32) {
        if let Some(t) = &self.tex {
            t.draw(sdl, ren, x, y);
        }
    }

    fn width(&self) -> i32 {
        self.tex.as_ref().map(|t| t.w).unwrap_or(0)
    }
}

fn run() -> Result<(), String> {
    let sdl = Sdl::load("libSDL2-2.0.so.0")?;
    let ttf = Ttf::load("libSDL2_ttf-2.0.so.0")?;
    // The app takes the remote's Back itself (LG's SDL; otherwise webOS closes the app on Back)
    sdl.hint("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true");
    sdl.hint("SDL_WEBOS_CURSOR_SLEEP_TIME", "1000");
    unsafe {
        if (sdl.init)(sdl::INIT_VIDEO | sdl::INIT_EVENTS) != 0 {
            return Err(format!("SDL_Init: {}", sdl.error()));
        }
        if (ttf.init)() != 0 {
            return Err("TTF_Init failed".into());
        }
    }
    let title = CString::new("Bolli DR").unwrap();
    let win = unsafe { (sdl.create_window)(title.as_ptr(), 0, 0, 1920, 1080, sdl::WINDOW_FULLSCREEN) };
    if win.is_null() {
        return Err(format!("SDL_CreateWindow: {}", sdl.error()));
    }
    let ren = unsafe { (sdl.create_renderer)(win, -1, sdl::RENDERER_ACCELERATED | sdl::RENDERER_PRESENTVSYNC) };
    if ren.is_null() {
        return Err(format!("SDL_CreateRenderer: {}", sdl.error()));
    }
    let (fp, bp) = (CString::new(FONT).unwrap(), CString::new(FONT_BOLD).unwrap());
    let font = unsafe { (ttf.open_font)(fp.as_ptr(), 30) };
    let big = unsafe { (ttf.open_font)(bp.as_ptr(), 56) };
    if font.is_null() || big.is_null() {
        return Err("TTF_OpenFont failed".into());
    }
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let grey = Color { r: 190, g: 190, b: 205, a: 255 };

    // A first frame at once, then the work
    let mut channel_label = Label::new();
    let mut status_label = Label::new();
    let mut info_label = Label::new();
    channel_label.set(&sdl, &ttf, ren, big, "Bolli DR", white);
    status_label.set(&sdl, &ttf, ren, font, "Henter kanaler…", grey);
    draw(&sdl, ren, &channel_label, &status_label, &info_label, true);
    log("first frame");

    // The video window the media server draws into, full screen under this surface
    let window_id = unsafe {
        let p = (sdl.create_exported_window)(0);
        if p.is_null() {
            return Err(format!("SDL_webOSCreateExportedWindow: {}", sdl.error()));
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    };
    let full = Rect { x: 0, y: 0, w: 1920, h: 1080 };
    let placed = unsafe { (sdl.set_exported_window)(CString::new(window_id.clone()).unwrap().as_ptr(), &full, &full) };
    log(&format!("video window {window_id} placed: {placed}"));

    let net = net::Net::new();
    let channels = dr::channels(&net)?;
    log(&format!("channels: {}", channels.iter().map(|c| c.title.as_str()).collect::<Vec<_>>().join(", ")));
    let player = Media::spawn(APP_ID.to_string(), window_id, net.clone());
    let mut index = 0usize;
    let mut bar_until = Instant::now() + BAR_FOR;
    let zap = |i: usize| {
        log(&format!("zap: {}", channels[i].title));
        player.send(Cmd::Play { master: channels[i].hls.clone(), max_height: 1080 });
    };
    zap(index);

    'main: loop {
        let mut ev = Event([0; 56]);
        while unsafe { (sdl.poll_event)(&mut ev) } != 0 {
            match ev.kind() {
                sdl::QUIT => break 'main,
                sdl::KEYDOWN => {
                    let code = ev.scancode();
                    log(&format!("key {code} repeat={}", ev.repeat()));
                    match code {
                        key::BACK | key::ESCAPE => break 'main,
                        key::UP | key::PAGE_UP | key::RIGHT => {
                            index = (index + 1) % channels.len();
                            zap(index);
                            bar_until = Instant::now() + BAR_FOR;
                        }
                        key::DOWN | key::PAGE_DOWN | key::LEFT => {
                            index = (index + channels.len() - 1) % channels.len();
                            zap(index);
                            bar_until = Instant::now() + BAR_FOR;
                        }
                        c if (key::NUM_1..=key::NUM_9).contains(&c) => {
                            let n = (c - key::NUM_1) as usize;
                            if n < channels.len() && n != index {
                                index = n;
                                zap(index);
                            }
                            bar_until = Instant::now() + BAR_FOR;
                        }
                        key::OK => bar_until = Instant::now() + BAR_FOR,


                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let st = player.status();
        let show = Instant::now() < bar_until || st.state != "spiller" || st.picture_ms.is_none();
        if show {
            channel_label.set(&sdl, &ttf, ren, big, &format!("{}  {}", index + 1, channels[index].title), white);
            let line = if !st.error.is_empty() {
                format!("Fejl: {}", st.error)
            } else {
                match (st.picture_ms, st.started_ms) {
                    (Some(ms), _) => format!("{}p · {} fps · billede efter {} ms", st.height, st.frame_rate.round() as i32, ms),
                    (None, Some(_)) => "Starter…".to_string(),
                    _ => "Indlæser…".to_string(),
                }
            };
            status_label.set(&sdl, &ttf, ren, font, &line, grey);
            info_label.set(&sdl, &ttf, ren, font, "CH+/CH−, op/ned eller 1-4 skifter kanal · Back afslutter", grey);
        }
        draw(&sdl, ren, &channel_label, &status_label, &info_label, show);
    }
    log("leaving");
    drop(player);
    unsafe {
        (sdl.destroy_renderer)(ren);
        (sdl.destroy_window)(win);
        (sdl.quit)();
    }
    Ok(())
}

/// The frame: transparent (the video plane shows through), the bar at the bottom when shown
fn draw(sdl: &Sdl, ren: *mut c_void, channel: &Label, status: &Label, info: &Label, bar: bool) {
    unsafe {
        (sdl.set_draw_blend_mode)(ren, 0);
        (sdl.set_draw_color)(ren, 0, 0, 0, 0);
        (sdl.clear)(ren);
        if bar {
            (sdl.set_draw_blend_mode)(ren, 1);
            (sdl.set_draw_color)(ren, 8, 8, 12, 200);
            (sdl.fill_rect)(ren, &Rect { x: 0, y: 820, w: 1920, h: 260 });
            (sdl.set_draw_color)(ren, 230, 0, 60, 255);
            (sdl.fill_rect)(ren, &Rect { x: 96, y: 868, w: 10, h: 72 });
        }
    }
    if bar {
        channel.draw(sdl, ren, 128, 866);
        status.draw(sdl, ren, 128, 950);
        info.draw(sdl, ren, 1824 - info.width(), 950);
    }
    unsafe { (sdl.present)(ren) };
}
