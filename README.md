# Justin's DR

*Uofficiel DR-afspiller i Rust: live-kanaler, programmer, guide og din egen DR-konto, til en rootet LG-tv (webOS) og til Mac.*

Justin's DR is an unofficial player for [DR](https://www.dr.dk)'s live channels and on-demand programmes. It is two native
Rust apps on one shared core:

| | App | For | Status |
|---|---|---|---|
| [`native/`](native) | **Justin's DR TV** (`justin-dr-tv`, version 0.10.3) | LG webOS TVs with root access | Developed on and used on one LG CX (webOS 5.6.2); no other model or webOS version tried. Runs on webosbrew's SDL3 (GPU renderer, vsync) |
| [`desktop/`](desktop) | **Justin's DR** (`justin-dr`, version 0.8.2) | macOS 12+ (AVPlayer); Wayland Linux (GStreamer) | macOS in use; the Linux build is written and configured but has not been run on real hardware |
| [`native/core/`](native/core) | `justin-dr-core` | both apps | DR's API, HLS, subtitles, login, settings, programme progress, live guide, scrub previews |

It is a rewrite in Rust of **[Bolli DR](https://github.com/aktiwers/bolli-dr) by aktiwers**, a web app for LG webOS and
Android TV that this repository was forked from. Bolli DR is the reference the native apps were ported from, screen by
screen (see [Acknowledgements](#acknowledgements)).

Justin's DR is not an official DR app. Programmes, images, names and logos belong to DR. You log in with your own DR
account (the app shows a code and a QR code for dr.dk/aktiver).

There are no screenshots here: every screen of the app shows DR's programme artwork, channel logos and subtitles, which are
DR's, not ours. Run the app to see it.

## What it does

The user interface is in Danish, like DR's.

- **Live:** DR1, DR2, DR Ramasjang, TVA Live and DRTV Ekstra, as a channel list with a preview or as a guide; watch live or from the start of a programme.
- **Forside, Kategorier, Børn and Søg:** browse and search DR's catalogue.
- **Konto:** log in with your DR account. **Se videre** and **Min liste** are your own, kept in sync with DR.
- **Series:** Fortsæt on the programme page, episodes checked off as you watch them, an episode shelf in the player and the next episode after the current one.
- **Min liste:** a plus/check button on the programme page shows whether the title is on your list and adds or removes it; **Markér som set / ikke set** on episodes and titles (held OK on the TV, right-click or `i` on the desktop).
- **Playback:** resume where you stopped, subtitles and DR's accessibility versions, quality choice. **Scrubbing** moves a target marker in growing steps with a picture of the scene over it (decoded from DR's keyframe playlist), then makes one seek.
- **TV:** made for the LG remote (arrows, OK, colour keys, GUIDE, CH +/–); with the Google TV remote setting a held OK opens the info panel. Om (Indstillinger) names the version and the commit the app was built from.
- **Desktop:** media keys, AirPods and Now Playing in macOS, picture in picture, matching the display's refresh rate to the video, and the login sealed with a key in the macOS Keychain.

What is done, what was tested where and what is still open is tracked in [native/PARITY.md](native/PARITY.md).

## Install

There are no published downloads yet: build the app you want (next section).

### LG webOS TV (rooted)

The TV app is a native ARM binary, so the TV must be rooted with the [webOS Homebrew project](https://www.webosbrew.org)
(Homebrew Channel). It was written for webOS 5.6.2 on an LG CX; other models and versions may or may not work.

1. Build the IPK (below): `native/dist/org.justin.dr.native_<version>_arm.ipk`.
2. Install it on the TV like any Homebrew IPK, for example with [Dev Manager Desktop](https://github.com/webosbrew/dev-manager-desktop)
   from the webOS Homebrew project, or `ares-install` from LG's webOS CLI.
3. Open **Justin's DR** from the launcher. Log in under **Konto**.

The app id is `org.justin.dr.native`. Its data (login, settings, resume positions) stays on the TV, in
`/media/developer/org.justin.dr.native-data/` (the app runs as a jailed user that cannot write `$HOME`); on the first
start it copies the data of an earlier build (Bolli DR native, or Justin's DR before 0.10.1 when it landed in `/tmp`), if
there is one. Its log is `/tmp/justin-dr-tv.log`.

### macOS

1. Build and package it (below): `desktop/dist/Justins-DR-macos.zip`.
2. Unzip it and move **Justin's DR.app** to Applications.
3. The app is signed with a personal Apple Development certificate and is not notarised. On the first start, right-click
   › Open, or run `xattr -dr com.apple.quarantine "Justin's DR.app"`.

### Linux (Wayland), untested

Build it from source (below). `cargo packager --release --formats deb,appimage` is configured in
[desktop/Cargo.toml](desktop/Cargo.toml) but has never been run. Needs Wayland, Vulkan and GStreamer 1.x with the
base, good, bad (waylandsink) and libav plugins.

## Build from source

### TV app

Needs [rustup](https://rustup.rs), [Zig](https://ziglang.org) (0.17.1 here; it is also the C++ compiler for OpenH264 and
brings the static libc++), [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) and [Bun](https://bun.sh), and a
network connection the first time: `build.rs` runs `scripts/fetch-sdl3.ts`, which downloads webosbrew's SDL3 for webOS
(`release-3.4.16-webos.6`, checked against a pinned sha256) into `native/vendor/sdl3`. Or set `SDL3_DIR` to a copy.

```sh
rustup target add armv7-unknown-linux-gnueabi
cd native
cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.28   # the LG CX has glibc 2.28
bun scripts/package.ts                                               # -> dist/org.justin.dr.native_<version>_arm.ipk
# a build to hand to others: no H.264 decoder (see "Three builds" below)
cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.28 --no-default-features --features sdl3 --target-dir target/dist
bun scripts/package.ts --dist                                        # -> dist/org.justin.dr.native_<version>_arm-dist.ipk
cargo test --release --workspace                                     # host tests of core and the TV app, no TV needed
bun test scripts                                                     # the packaging scripts' and the notices' tests
```

Use rustup's toolchain, not a package manager's `rustc` (it has no armv7 standard library). The host tests link the
Mac's SDL3 (`brew install sdl3`) and compile OpenH264 (C++) with the system compiler. The TV's own SDL2, SDL2_ttf,
SDL2_image and libwebp are loaded at run time (the SDL2 fallback and the artwork), so they are not shipped; the IPK holds
the binary, the icons, `LICENSE`, `THIRD-PARTY-NOTICES.txt` and `SOURCE.txt`.

`scripts/package.ts` stops when `THIRD-PARTY-NOTICES-tv.txt` (`-tv-dist.txt` with `--dist`) no longer matches
`Cargo.lock`: regenerate them with `bun scripts/licenses.ts all --write` (see [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md)).

### Desktop app

```sh
cd desktop
cargo build --release          # target/release/justin-dr
cargo test --release
scripts/bundle.sh              # macOS: dist/Justin's DR.app and dist/Justins-DR-macos.zip (needs cargo-packager, Bun)
# a build to hand to others: Cisco's OpenH264, downloaded by the user (see "Three builds" below)
cargo build --release --no-default-features --features h264-cisco
scripts/bundle.sh --dist       # -> dist/Justins-DR-macos-dist.zip
```

It is its own Cargo workspace. GPUI is heavy to compile (it needs several GB of free memory), and OpenH264 (scrub
previews) needs a C++ compiler (Xcode's command line tools on macOS). `scripts/bundle.sh` checks that
`THIRD-PARTY-NOTICES-desktop.txt` is current and puts `LICENSE`, the notices and `SOURCE.txt` in the bundle. Linux needs the
development packages for Wayland, xkbcommon, Vulkan, fontconfig, freetype and GStreamer. `scripts/bundle.sh` signs with
the author's own certificate (see [desktop/README.md](desktop/README.md)): for your own copy, run the binary or sign with
your own identity. `scripts/remote-build.sh` is a personal helper that builds on another Mac over ssh; you do not need it.

### Three builds: which H.264 decoder for the scrub preview

The scrub preview decodes keyframes with OpenH264, and H.264 is patented: Cisco's royalty-free patent licence covers
only the OpenH264 binaries Cisco builds itself. So each app builds in one of these variants
([native/docs/h264-variants.md](native/docs/h264-variants.md)):

- **Local** (the default, cargo feature `h264-source`): OpenH264 compiled in from source. For your own use; don't hand
  these builds to others.
- **Desktop distribution** (`--no-default-features --features h264-cisco`, `bundle.sh --dist`): no OpenH264 in the app.
  At the first scrub it asks whether to download Cisco's own OpenH264 library from Cisco; it checks the file against a
  pinned sha256 and loads it. Indstillinger has the switch (*Forhåndsvisning ved spoling (OpenH264 fra Cisco)*) with
  Cisco's attribution, and the notices carry Cisco's binary licence, as that licence asks.
- **TV distribution** (`--no-default-features --features sdl3`, `package.ts --dist`): no decoder; scrubbing works and
  its card shows the time only. Cisco's ARM Linux library needs glibc 2.34, which webOS 5 (2.28) does not have.

## Repository layout

| Path | What |
|---|---|
| `native/` | The TV app (SDL3 UI with the TV's SDL2 as fallback, the TV's media server, a local decrypting HLS proxy), [PARITY.md](native/PARITY.md) and [docs/](native/docs); `native/scripts/` has packaging, the SDL3 download and the licence tooling |
| `native/core/` | `justin-dr-core`, shared by both apps ([README](native/core/README.md)) |
| `desktop/` | The GPUI desktop app ([README](desktop/README.md), [video notes](desktop/docs/video.md), [app icon](desktop/docs/icon.md)) |
| `src/`, `apps/`, `android/`, `build.mjs`, `package.json`, `assets/` | The original **Bolli DR** web app by aktiwers (TypeScript, ES5). The native apps follow its behaviour; it is no longer built or released from here |

## The original web app

`src/`, `apps/`, `android/`, `assets/` and the build scripts at the top level are Bolli DR as aktiwers made it: a web app
for webOS 3+ (Chrome 38) and Google TV / Android TV, and the specification Justin's DR was ported from. It keeps its own
name. Its releases (APK and IPK), its Downloader code and its Homebrew Channel repository
(`https://aktiwers.github.io/bolli-homebrew/apps.json`) install **that** app, not this one; they are described at
[github.com/aktiwers/bolli-dr](https://github.com/aktiwers/bolli-dr). To build it from this checkout: `npm install`, then
`npm run build` (output in `apps/bolli-dr`).

## Acknowledgements

Justin's DR would not exist without **[Bolli DR](https://github.com/aktiwers/bolli-dr) by [aktiwers](https://github.com/aktiwers)**.
Its design, screens, key handling, settings, the way it talks to DR's services and its subtitle and accessibility
choices are what the native apps reproduce, and its TypeScript source is the specification they were checked against.
This repository is a fork of it and keeps its history. Thank you.

Bolli DR in turn thanks the Kodi add-on for DR TV, yt-dlp, webOS Homebrew and Glasshouse for their work with DR's and LG's
services; those thanks carry over. The libraries, fonts and icons the apps use are listed in
[ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md), among them [GPUI](https://github.com/zed-industries/zed) (Zed Industries) with
[GPUI Kit](https://github.com/longbridge/gpui-kit) (Longbridge), [SDL3](https://libsdl.org) as built for webOS by the
[webOS Homebrew](https://www.webosbrew.org) project, [OpenH264](https://github.com/cisco/openh264) (Cisco),
[GStreamer](https://gstreamer.freedesktop.org), and the projects the TV code learned the remote and the Luna bus from,
plx-native and ytnative.

## Disclaimer

Justin's DR is an independent hobby project. It is not made, endorsed or supported by DR, LG or Apple. It plays what DR
offers to anyone with a DR account, through the web services DR's own web player uses; it cannot play anything your
account cannot. DR's programmes, images, names and logos belong to DR. Use it at your own risk.

## Licence

[GPL-3.0-only](LICENSE), like the original. The web app is © aktiwers and contributors; the native apps (`native/`,
`desktop/`) are © 2026 Justin Fabricius. Details and third-party licences: [ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md);
the notices of every compiled-in library are in [THIRD-PARTY-NOTICES-tv.txt](THIRD-PARTY-NOTICES-tv.txt) and
[THIRD-PARTY-NOTICES-desktop.txt](THIRD-PARTY-NOTICES-desktop.txt) (the distribution builds':
[-tv-dist](THIRD-PARTY-NOTICES-tv-dist.txt), [-desktop-dist](THIRD-PARTY-NOTICES-desktop-dist.txt)).

**Source for binaries (GPL-3.0 §6):** the IPK and the macOS app carry `LICENSE`, the notices and a `SOURCE.txt`; the
corresponding source is this repository at the commit named there and in Om. The local builds use OpenH264 built from
source, so Cisco's patent licence for its own binaries does not cover them: they are for personal use. Builds for others
are the distribution variants (above), which contain no OpenH264.
