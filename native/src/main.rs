//! Justin's DR on the TV: Bolli DR's web app (src/, TypeScript) in Rust on the TV's own SDL2, for LG webOS. The UI is drawn
//! with the TV's SDL2 renderer, LG's fonts (SDL2_ttf) and DR's artwork (SDL2_image), all dlopened (src/sdl.rs);
//! live channels play through the TV's media server into an exported video window under the app's surface
//! (media.rs). (Feeding frames to NDL DirectMedia from the app was tried first: its low-delay decoder showed DR's
//! B-frame video choppily, so that player, its TS demuxer and AAC decoder are gone.)
//!
//! Layout: app.rs the shell (menu, sections, view stack, focus, live playback), ui/ the framework (View trait,
//! drawing, images, theme, tiles, rows, menu), views/ the screens. DR's API (ports of src/dr/api/*.ts), the models
//! behind the screens and the store are the `justin-dr-core` crate (core/), shared with the desktop app.

// The platform-independent code is the `justin-dr-core` crate; these re-exports keep `crate::api::...` and friends
// as the paths the TV app's modules use
pub use justin_dr_core::{api, danish_time, hls, hlsproxy, jobs, live, livewatch, marking, mylist, net, osk, playstate, prefetch, qr, scrub, series, session, settings, starttiming, subtitles, thumbs, vod};

mod app;
mod datadir;
mod dr;
mod keys;
mod lifecycle;
mod luna;
mod media;
mod misc;
mod shell;
mod sdl;
mod ui;
mod views;
mod vodhold;

use std::io::Write;
use std::time::Instant;

const LOG: &str = "/tmp/justin-dr-tv.log";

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
    justin_dr_core::set_log_hook(log);
    // --probe: load the TV's libraries and every symbol, no window (a check over SSH that disturbs nothing)
    if std::env::args().any(|a| a == "--probe") {
        let r = sdl::Sdl::load("libSDL2-2.0.so.0")
            .and_then(|_| sdl::Ttf::load("libSDL2_ttf-2.0.so.0"))
            .and_then(|_| sdl::Img::load("libSDL2_image-2.0.so.0"));
        println!("{}", match r {
            Ok(_) => "probe ok: SDL2, SDL2_ttf, SDL2_image".to_string(),
            Err(e) => format!("probe failed: {e}"),
        });
        // --probe-net: DR's channels and front page over HTTPS from the TV
        if std::env::args().any(|a| a == "--probe-net") {
            let net = net::Net::new();
            match dr::channels(&net) {
                Ok(c) => println!("channels: {}", c.iter().map(|c| c.title.as_str()).collect::<Vec<_>>().join(", ")),
                Err(e) => println!("channels failed: {e}"),
            }
            match api::catalog::get_page(&net, "/") {
                Ok(p) => println!("forside: {} rows: {}", p.rows.len(), p.rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>().join(" | ")),
                Err(e) => println!("forside failed: {e}"),
            }
        }
        return;
    }
    let _ = std::fs::remove_file(LOG);
    log(&format!("start {} APPID={:?}", env!("CARGO_PKG_VERSION"), std::env::var("APPID").ok()));
    if let Err(e) = app::run() {
        log(&format!("error: {e}"));
        std::process::exit(1);
    }
    log("exit");
}
