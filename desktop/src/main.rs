//! Bolli DR for the desktop: a GPUI app for macOS and Wayland Linux.

mod app;
mod cli;
mod dr;
mod nav;
mod player;
mod theme;

use gpui_kit::*;

pub const APP_ID: &str = "dk.bolli.desktop";

fn main() {
    let opts = match cli::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("bolli-desktop: {e}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    };
    if opts.help {
        print!("{}", cli::USAGE);
        return;
    }

    gpui_kit::platform::application().with_assets(gpui_kit::assets::Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(opts.width), px(opts.height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Bolli DR".into()), appears_transparent: true, ..Default::default() }),
            app_id: Some(APP_ID.into()),
            window_min_size: Some(size(px(800.0), px(450.0))),
            // Transparent: the video sits under GPUI's surface and shows where the app paints nothing
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let o = opts.clone();
        // Not gpui_kit::open_window: its Root may paint a background over the video hole
        if let Err(e) = cx.open_window(options, move |window, cx| cx.new(|cx| app::BolliApp::new(o, window, cx))) {
            eprintln!("bolli-desktop: cannot open a window ({e})");
            cx.quit();
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
