//! Bolli DR for the desktop: a GPUI app for macOS and Wayland Linux, on the shared bolli-core (DR's API, the
//! screens' models, the store and the login).

mod app;
mod cli;
mod display;
mod media;
mod nav;
mod player;
mod screens;
mod theme;
mod ui;

use gpui_kit::*;

/// The app's id: the macOS bundle id and data directory, the Wayland app_id
pub const APP_ID: &str = "org.bolli.dr.desktop";

gpui_kit::actions!(bolli, [Quit, ToggleFullScreen, TogglePip, Minimize, Hide, HideOthers, ShowAll]);

/// The menu bar (the app menu is titled by the bundle's name, "Bolli DR") and its key bindings. ⌃⌘F is the Mac's
/// full-screen key; ⌘F stays as the app's old one (the first binding is the one the menu shows).
fn set_up_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // A menu's action runs while GPUI updates the active window, so the window is changed after that (deferred)
    cx.on_action(|_: &ToggleFullScreen, cx| {
        cx.defer(|cx| {
            if let Some(w) = cx.active_window().or_else(|| cx.windows().into_iter().next()) {
                let _ = w.update(cx, |_, window, _| window.toggle_fullscreen());
            }
        })
    });
    cx.on_action(|_: &TogglePip, cx| {
        cx.defer(|cx| {
            if let Some(w) = cx.windows().into_iter().find_map(|w| w.downcast::<app::BolliApp>()) {
                let _ = w.update(cx, |app, _, cx| app.toggle_pip(cx));
            }
        })
    });
    cx.on_action(|_: &Minimize, cx| {
        cx.defer(|cx| {
            if let Some(w) = cx.active_window() {
                let _ = w.update(cx, |_, window, _| window.minimize_window());
            }
        })
    });
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-f", ToggleFullScreen, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
    ]);
    cx.set_menus(vec![
        Menu::new("Bolli DR").items([
            MenuItem::os_submenu("Tjenester", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Skjul Bolli DR", Hide),
            MenuItem::action("Skjul andre", HideOthers),
            MenuItem::action("Vis alle", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Afslut Bolli DR", Quit),
        ]),
        Menu::new("Vindue").items([
            MenuItem::action("Minimer", Minimize),
            MenuItem::separator(),
            MenuItem::action("Fuld skærm til/fra", ToggleFullScreen),
            MenuItem::action("Billede i billede", TogglePip),
        ]),
    ]);
}

/// Where the store (login, settings, resume positions) lives: ~/Library/Application Support/org.bolli.dr.desktop on
/// macOS, ~/.local/share/org.bolli.dr.desktop on Linux
fn data_dir() -> std::path::PathBuf {
    dirs::data_dir().unwrap_or_else(std::env::temp_dir).join(APP_ID)
}

fn log_line(line: &str) {
    eprintln!("bolli-core: {line}");
}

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
    bolli_core::set_log_hook(log_line);
    bolli_core::session::init(&data_dir());
    // GPUI decodes WebP; --jpg asks for JPEG (the schedules' pictures follow)
    bolli_core::api::catalog::set_webp(!opts.jpg);

    gpui_kit::platform::application().with_assets(gpui_kit::assets::Assets).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        set_up_menus(cx);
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
