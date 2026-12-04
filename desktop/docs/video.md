# Video in the desktop app

GPUI has no video element. **Decision (Justin, 2026-12-04): each OS plays video with its own player**, behind one
Rust trait (`src/player/mod.rs`, `trait Player`: load / play / pause / seek / position / duration / state /
poll_events / set_video_rect / stats / stop). The mpv options (libmpv render API into a GPUI image, or an
mpv-owned window) were dropped before they were prototyped, so there are no numbers for them here.

| OS | Player | Where the frames go |
|---|---|---|
| macOS | AVFoundation: `AVPlayer` + `AVPlayerLayer` (objc2-av-foundation 0.3.2) — `src/player/avf.rs` | an `NSView` hosting the `AVPlayerLayer`, added to the window's `contentView` **below** GPUI's view |
| Linux (Wayland) | GStreamer `playbin3` (hlsdemux2) + `waylandsink` (gstreamer-rs 0.25) — `src/player/gst.rs` | a `wl_subsurface` "holder" **below** GPUI's `wl_surface`; waylandsink draws in a subsurface of the holder |

## The overlay: video under a transparent GPUI window

GPUI opens the window with `WindowBackgroundAppearance::Transparent`: its Metal/Vulkan surface has alpha, and the
app paints nothing where the video should show. The player view sits **under** GPUI's surface, so everything GPUI
draws (OSD, subtitles, menus, focus rings) composites on top. No frame passes through the app: the decoder hands
frames to the compositor (CoreAnimation, or the Wayland compositor) directly.

- macOS: GPUI's `GPUIView` is a subview of the window's `contentView` (gpui-pre-macos `window.rs`; GPUI puts its
  own blur view under it the same way). `AvPlayer::new` adds a black, layer-hosting `NSView` over the whole window
  with `addSubview:positioned:NSWindowBelow relativeTo:nil`; the `AVPlayerLayer` is a sublayer of it, and
  `set_video_rect` moves that layer (in a `CATransaction` without animation): the whole window in the players, the
  preview box on the Live screen. Where GPUI paints nothing outside the video, the window is black, not see-through.
- On demand starts at the resume position: `Player::load_at(url, start)`; AVPlayer waits for the item to be
  `ReadyToPlay`, seeks, then plays (no frame from 0 first).
- Seeks are exact where the user asked for a time: `Player::seek(s, Seek::Exact)` is
  `seekToTime:toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero` (GStreamer: `ACCURATE`) for the resume
  position, a click on the bar, the skip buttons, Start forfra and the arrow presses' final target. While arrow
  presses come, each goes with `Seek::Fast` (plain `seekToTime:`, the keyframe before; GStreamer `KEY_UNIT`). Before,
  a resume at 1:47 started at 1:42; measured on the mini (626929): resume 108 s → playing at 108.05 s, clicks on the
  bar 533.17 s → 533.2 s and 1000.85 s → 1000.8 s (paused, `--stats`).
- Wayland: `waylandsink` embeds by creating a subsurface of the surface it is given, and Wayland stacks a new
  subsurface *above* its parent, which would cover the UI. So the app creates its own subsurface first, on
  GPUI's `wl_display` (wayland-backend `client_system`, `Backend::from_foreign_display`): it calls `place_below`
  on GPUI's surface, attaches a black XRGB buffer the size of the video area (which maps it and gives the
  letterbox colour), and sets an empty input region so clicks reach GPUI. waylandsink gets that holder as its window
  handle, plus a `GstWaylandDisplayHandleContextType` context holding GPUI's `wl_display`. The whole video
  subtree then composites under the UI.
- The app opens its window with `cx.open_window`, not `gpui_kit::open_window`, because gpui-component's `Root`
  lets plugins style the root, which could paint over the video hole.

## Measurements: macOS, Mac mini M1 (8 GB), macOS 27.2.1

Setup: release build, DR1 live (`customFields.hlsURL` of list 155156,
`drlivedr1hls.akamaized.net/.../master.m3u8`, TS segments, H.264 High@4.2 1920x1080 at 50 fps, 8.6 Mbit/s top
variant). Display: 1920x1080 at 60 Hz. CPU is `top -l 31 -s 2` (60 s, first sample dropped), averaged per
process, in % of **one** core (the M1 has 8, so 100 % = 1/8 of the machine). The run starts 25 s after launch.
Dropped frames and stalls come from `AVPlayerItem.accessLog` (summed over all events); the app prints them
every 5 s with `--stats`.

| Run | Variant played | bolli-desktop | VTDecoderXPCService | coreaudiod | WindowServer | Dropped frames | Stalls |
|---|---|---|---|---|---|---|---|
| Idle desktop, app not running | – | – | – | 0.0 | 0.3 | – | – |
| DR1, 1280x720 window | 1280x720p50, 6.1 Mbit/s (AVPlayer caps the variant to the layer size) | 5.9 (max 12.8) | 4.4 | 6.1 | 32.0 | 17, all at start (variant switch) | 0 |
| **DR1, 1920x1080 window** | **1920x1080p50, 8.6 Mbit/s** | **6.5 (max 12.0)** | **5.5** | **6.3** | **38.8 (max 42.6)** | **31 in the first 10 s, then 0 over 90 s** | **0** |
| Same, experiment: video view *above* GPUI (no overlay) | 1920x1080p50 | 6.8 | 5.4 | 6.2 | 38.8 | 5 at start | 0 |

- **1080p50 total: about 57 % of one core (≈ 7 % of the machine)**, nearly all of it in system processes:
  WindowServer compositing a 50 fps 1080p layer in a window, coreaudiod, and the VideoToolbox decoder service.
  The app itself uses 6.5 %, mostly GPUI redrawing the OSD stats line. RSS is 131 MB.
- **The overlay is free:** with the video above GPUI's view (OSD hidden, screenshot
  `screenshots/macos-experiment-video-above-ui.jpg`), WindowServer was the same 38.8 %. So a transparent GPUI
  layer over the video adds no measurable compositing cost.
- Startup: the player reported Playing 1.5 s after launch (catalog fetch included). AVPlayer starts on a lower
  variant and switches to 1080p50 within about 8 s. The 17 to 31 dropped frames all happen around that switch.
- **A/V sync was not instrumented.** AVPlayer clocks video to audio itself; nothing looked off. On a 60 Hz display,
  50 fps content has inherent 5:6 cadence judder; a follow-up is `AVDisplayCriteria`/display mode matching
  (switch the display to 50 Hz in fullscreen).
- **AES-128 on demand works natively.** Title 626929's `/dk/encrypted/` fMP4 master (separate audio
  renditions, `EXT-X-KEY:METHOD=AES-128`, byte-range `EXT-X-MAP`) played straight from DR's address, with no
  proxy: 1920x1080 after 5 s, 0 dropped frames over 41 s (`screenshots/macos-encrypted-vod.jpg`). The TV's
  decrypting proxy (`native/src/hlsproxy.rs`) is **not needed on macOS**.

Reproduce: `target/release/bolli-desktop --play DR1 --stats --quit-after 100 --size 1920x1080`,
and in another shell `top -l 31 -s 2 -stats pid,command,cpu -o cpu`.

### On demand in the full app (step 2, bolli-core)

Same machine and method, 2026-12-04: the full app on bolli-core, title 626929 ("The Other Bennet Sister" episode
1, `/dk/encrypted/` fMP4 AES-128, 1080p25) played from DR's address by
`target/release/bolli-desktop --play-path /episode/the-other-bennet-sister_626929 --size 1920x1080 --stats --quit-after 100`,
`top` from 25 s after launch for 60 s (30 samples), subtitles (DR's WebVTT) on, the bar hidden.

| Process | CPU avg (% of one core) | max |
|---|---|---|
| bolli-desktop | 5.2 | 11.2 |
| VTDecoderXPCService | 2.8 | 3.4 |
| coreaudiod | 5.5 | 5.7 |
| WindowServer | 21.9 | 24.0 |

AVPlayer played the 1920x1080 variant (6.5 Mbit/s), 0 dropped frames, 0 stalls; bolli-desktop RSS 125 MB. The app
redraws only when what shows changes (the subtitle text, the second of the clock): a tick every 100 ms reads the
position, a frame is drawn about once a second. Screenshots: `screenshots/desktop-vod-*.jpg`.

## Linux (Wayland)

**Status: type-checked only.** `cargo check --release --locked` passed (no errors, no warnings) in an aarch64
Debian trixie container (GStreamer 1.26.2, Wayland-only gpui-kit: `x11rb` is not in the dependency graph). The
release build, a headless-sway run and the measurements were stopped this round: the Mac mini doesn't have the
memory for a container build next to its services, and jufalicious's disk is full. Next: build natively on
justin-aorus (`CARGO_TARGET_DIR=/mnt/games/.cargo-target/bolli-desktop`) when it is online, then measure DR1
1080p50 there (NVDEC). Design notes:

- Decoders: `playbin3` autoplugs by rank. Unless `BOLLI_HWDEC=0`, `GstPlayer::new` raises the rank of the
  hardware H.264/H.265/AV1 decoders that are present (`nvh264dec`… NVDEC on Justin's NVIDIA PC, `vah264dec`…
  VA-API), with `avdec_h264` (libav, software) as the fallback.
- AES-128 HLS: hlsdemux2 decrypts `METHOD=AES-128` itself, so the proxy should not be needed here either.
  This is unverified on Linux until it runs against 626929.
- Headless tests have no audio server: set `BOLLI_AUDIO_SINK="fakesink sync=true"`, which keeps the clock.
- Stats come from waylandsink's `stats` property (`rendered`, `dropped`), the decoder from the pipeline's
  `Decoder/Video` element.
- Open risk on NVIDIA: NVDEC output must reach waylandsink as dmabuf (or be copied to shm by `videoconvert`).
  Measure on justin-aorus when it is back online. If that copy is too costly, the fallbacks are VA-API through
  nvidia-vaapi-driver (dmabuf), or `gtk4paintablesink`-style GL upload into a GPUI surface.
