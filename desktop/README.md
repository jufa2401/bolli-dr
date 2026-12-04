# Bolli DR desktop

A GPUI app (Longbridge's GPUI Kit: `gpui-kit =0.12.0`, gpui-pre 0.3.15, gpui-component 0.12) for macOS and Wayland
Linux. This is its own Cargo workspace (own `Cargo.lock` and `target/`); it never touches `native/`'s.

```sh
cargo build --release
target/release/bolli-desktop                      # Forside
target/release/bolli-desktop --play DR1 --stats   # live DR1, player stats every 5 s
target/release/bolli-desktop --help
```

Keys: arrows move (menu ↔ rows), Enter opens, Esc goes back or stops the video, Space pauses, F toggles fullscreen.
Mouse: hover focuses, click opens.

## Status (step 1: spike + skeleton)

- Window in the Bolli dark theme (`apps/bolli-dr/themes/bolli.css` sizes; the web app's 1280x720 CSS px = GPUI
  logical px), a section menu (Forside, Live, Guide, Søg, Konto, Indstillinger), DR front-page rows and live channels
  with real artwork from DR's ResizeImage service (WebP, `--jpg` for JPEG), keyboard and mouse focus.
- Video: each OS's own player behind `trait Player`, drawn under the transparent GPUI window, with the OSD and
  subtitles on top. See [docs/video.md](docs/video.md) for the decision and measurements. Live channels play;
  on demand plays through `--play <HLS URL>` (AES-128 included).
- `src/dr.rs` is a minimal catalog fetch for the spike, **to be replaced by bolli-core**.
- macOS: built and run on the Mac mini (screenshots in `docs/screenshots/`).
- Linux: the GStreamer backend is written and passes `cargo check --release` (Wayland-only: gpui-kit default
  features off, no x11rb), but it has **not been built or run** yet. Next: build natively on justin-aorus.

## Plan: the full UI on bolli-core

1. Depend on `bolli-core = { path = "../native/core" }` once jf/core-split lands. Delete `src/dr.rs` and use
   core's catalog (pages, lists, paging, "Se alle"), image URLs, schedules (Guide, now/next for Live), search,
   device login and session (Konto), and settings.
2. Keep the GPUI layer thin: one view per section (`views/forside.rs`, `live.rs`, `guide.rs`, `search.rs`,
   `account.rs`, `settings.rs`) over core's models. Keep `nav.rs` as the pure focus model (extend it with grids
   and a detail page) and unit-test it like core.
3. Player: on-demand items through core's video resolver (`/items/{id}/videos`), resume points, next episode.
   Subtitles: core's WebVTT parser, drawn by GPUI over the video, timed by `Player::position()`. Audio and
   subtitle track choice through AVMediaSelection or playbin3 streams.
4. The TV's decrypting HLS proxy stays out of desktop builds: AVPlayer decrypts AES-128 natively (verified),
   and so should hlsdemux2 (to verify on Linux).
5. Packaging: an `.app` bundle with an icon for macOS; a `.desktop` file, icons and app_id `dk.bolli.desktop` for Linux
   (install layout as in the linux-gpui-headless skill), once justin-aorus is back online.
