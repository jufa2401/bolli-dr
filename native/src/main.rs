//! Bolli DR native, step 0: a full-screen SDL2 window on the TV's GPU, text in LG's own font, the remote's keys
//! logged (to learn webOS's codes), Back or 120 s ends it. Proves the toolchain, the IPK and the window before the
//! player (NDL DirectMedia) goes in.

mod sdl;

use sdl::{Color, Event, Rect, Sdl, Text, Ttf};
use std::ffi::CString;
use std::io::Write;
use std::time::Instant;

const LOG: &str = "/tmp/bolli-native.log";
const FONT: &str = "/usr/share/fonts/LG_Smart_UI-Regular.ttf";
const FONT_BOLD: &str = "/usr/share/fonts/LG_Smart_UI-SemiBold.ttf";
/// SDLK_AC_BACK, what LG's SDL sends for the remote's Back
const KEY_BACK: i32 = 0x4000_010E;
const KEY_ESCAPE: i32 = 27;

fn log(line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = writeln!(f, "{line}");
    }
}

fn main() {
    let started = Instant::now();
    // --probe: load the TV's libraries and every symbol, no window (a check over SSH that disturbs nothing)
    if std::env::args().any(|a| a == "--probe") {
        let r = Sdl::load("libSDL2-2.0.so.0").and_then(|_| Ttf::load("libSDL2_ttf-2.0.so.0"));
        println!("{}", match r { Ok(_) => "probe ok: SDL2 + SDL2_ttf symbols resolved".to_string(), Err(e) => format!("probe failed: {e}") });
        return;
    }
    let _ = std::fs::remove_file(LOG);
    log(&format!("start: APPID={:?}", std::env::var("APPID").ok()));
    if let Err(e) = run(started) {
        log(&format!("error: {e}"));
        std::process::exit(1);
    }
    log("exit");
}

fn run(started: Instant) -> Result<(), String> {
    let sdl = Sdl::load("libSDL2-2.0.so.0")?;
    let ttf = Ttf::load("libSDL2_ttf-2.0.so.0")?;
    // The app takes the remote's Back itself (LG's SDL hint; otherwise webOS closes the app on Back)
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
    let (mut w, mut h) = (0, 0);
    unsafe { (sdl.get_renderer_output_size)(ren, &mut w, &mut h) };
    log(&format!("window {w}x{h} after {} ms", started.elapsed().as_millis()));

    let font_path = CString::new(FONT).unwrap();
    let bold_path = CString::new(FONT_BOLD).unwrap();
    let font = unsafe { (ttf.open_font)(font_path.as_ptr(), 32) };
    let big = unsafe { (ttf.open_font)(bold_path.as_ptr(), 72) };
    if font.is_null() || big.is_null() {
        return Err("TTF_OpenFont failed".into());
    }
    let white = Color { r: 255, g: 255, b: 255, a: 255 };
    let grey = Color { r: 170, g: 170, b: 185, a: 255 };
    let heading = Text::new(&sdl, &ttf, ren, big, "Bolli DR · native (Rust)", white).ok_or("text")?;
    let hint = Text::new(&sdl, &ttf, ren, font, "Tryk på knapper på fjernbetjeningen · Back afslutter", grey).ok_or("text")?;
    let mut lines: Vec<Text> = Vec::new();
    let mut frames: u32 = 0;
    let mut fps_text: Option<Text> = None;
    let mut fps_at = Instant::now();
    let mut first_frame = true;

    'main: loop {
        let mut ev = Event([0; 56]);
        while unsafe { (sdl.poll_event)(&mut ev) } != 0 {
            match ev.kind() {
                sdl::QUIT => break 'main,
                sdl::KEYDOWN if !ev.repeat() => {
                    let (code, scan) = (ev.keycode(), ev.scancode());
                    let line = format!("key down: sym=0x{code:x} scancode={scan} at {} ms", started.elapsed().as_millis());
                    log(&line);
                    if code == KEY_BACK || code == KEY_ESCAPE {
                        break 'main;
                    }
                    if let Some(t) = Text::new(&sdl, &ttf, ren, font, &line, white) {
                        lines.push(t);
                        if lines.len() > 12 {
                            lines.remove(0).free(&sdl);
                        }
                    }
                }
                _ => {}
            }
        }
        if started.elapsed().as_secs() >= 120 {
            log("120 s: done");
            break;
        }
        unsafe {
            (sdl.set_draw_color)(ren, 13, 13, 18, 255);
            (sdl.clear)(ren);
            // An accent bar, so a frame is plainly the app's
            (sdl.set_draw_color)(ren, 230, 0, 60, 255);
            (sdl.fill_rect)(ren, &Rect { x: 96, y: 96, w: 12, h: 96 });
        }
        heading.draw(&sdl, ren, 132, 100);
        hint.draw(&sdl, ren, 132, 220);
        for (i, t) in lines.iter().enumerate() {
            t.draw(&sdl, ren, 132, 320 + i as i32 * 48);
        }
        if let Some(t) = &fps_text {
            t.draw(&sdl, ren, w - t.w - 96, 100);
        }
        unsafe { (sdl.present)(ren) };
        if first_frame {
            first_frame = false;
            log(&format!("first frame after {} ms", started.elapsed().as_millis()));
        }
        frames += 1;
        if fps_at.elapsed().as_secs() >= 1 {
            let fps = frames as f64 / fps_at.elapsed().as_secs_f64();
            if let Some(t) = fps_text.take() {
                t.free(&sdl);
            }
            fps_text = Text::new(&sdl, &ttf, ren, font, &format!("{fps:.0} fps"), grey);
            frames = 0;
            fps_at = Instant::now();
        }
    }
    unsafe {
        (sdl.destroy_renderer)(ren);
        (sdl.destroy_window)(win);
        (sdl.quit)();
    }
    Ok(())
}
