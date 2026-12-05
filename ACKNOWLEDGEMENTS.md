# Acknowledgements and licences

## The original: Bolli DR by aktiwers

Justin's DR is a fork and a native rewrite of **[Bolli DR](https://github.com/aktiwers/bolli-dr)**, the web app by
**aktiwers** (GPL-3.0-only), and would not exist without it. The native apps reproduce its screens, key handling,
settings, subtitle and accessibility choices and the way it talks to DR's services; its TypeScript source (`src/`) is
the specification they were ported from and checked against ([native/PARITY.md](native/PARITY.md)). The web app's
files stay in this repository as they were made, under its name and licence: `src/`, `apps/`, `android/`, `assets/`,
`build.mjs`, `package.json`, `tsconfig.json`.

Bolli DR in turn thanks the Kodi add-on for DR TV, yt-dlp, the webOS Homebrew project and Glasshouse for their work with
DR's and LG's services. The Om (About) page of both native apps repeats that thanks.

## Copyright and licence

Everything in this repository is under the **GNU General Public License, version 3 only** ([LICENSE](LICENSE), the
unmodified FSF text; `license = "GPL-3.0-only"` in each Cargo.toml and in package.json). GPL-3.0 allows the derivative
work and requires it to stay GPL-3.0, which is why the native apps are GPL-3.0 too.

| Part | Copyright |
|---|---|
| The Bolli DR web app (`src/`, `apps/`, `android/`, `assets/`, build files) | aktiwers and contributors |
| The native apps and the shared core (`native/`, `desktop/`) | Copyright (C) 2026 Justin Fabricius |

`LICENSE` is deliberately left as the plain GPL text: it holds no copyright line, and the FSF text may not be changed.
The copyright of the native apps is stated here, in the Cargo.toml `authors` and in the macOS bundle's
`NSHumanReadableCopyright`; the TV app's package description credits Bolli DR. The git history records who wrote what.

## Not affiliated with DR

Justin's DR is an independent project. DR, DRTV, DR1, DR2, DR Ramasjang, TVA and the other names, logos, programmes,
images and subtitles belong to DR (Danmarks Radio). LG, webOS, Apple, macOS and the other product names belong to their
owners. The app icon is a drawing of our own ([desktop/scripts/make-icon.swift](desktop/scripts/make-icon.swift)), not DR's logo.

## Fonts, icons and other bundled assets

- **TV app:** bundles no fonts. It draws text with the TV's own `LG_Smart_UI` fonts (through fontdue) and decodes WebP
  artwork with the TV's own libwebp, loaded at run time; with the SDL2 fallback (below) it uses the TV's SDL2, SDL2_ttf
  and SDL2_image. Its launcher icons (`native/icons/`) are our own drawing.
- **Desktop app:** bundles no fonts. Its icons (`desktop/icons/`) are our own drawing. The UI's symbols come from
  [Lucide](https://lucide.dev) (ISC licence, Copyright (c) 2026 Lucide Icons and Contributors), embedded through the
  `gpui-kit-assets` crate.
- **Web app (`apps/bolli-dr/`):** [Inter](https://github.com/rsms/inter) (SIL Open Font License 1.1, Copyright (c) 2016 The
  Inter Project Authors; [licence](apps/bolli-dr/themes/fonts/Inter-LICENSE.txt)) and Kazuhiko Arase's QR Code Generator for
  JavaScript (MIT; [licence](apps/bolli-dr/vendor/qrcode-LICENSE.txt)).

## Software the native apps are built on

Every dependency is open source under its own licence; the exact versions are in `native/Cargo.lock` and
`desktop/Cargo.lock`. The licences declared by the crates the apps build on (checked with `cargo metadata`) are
permissive: MIT, Apache-2.0, ISC, BSD, Zlib, Unlicense/CC0, Unicode-3.0, with a few MPL-2.0 build and platform
helpers in the desktop's tree (`cbindgen`, `dwrote`, `option-ext`) and CDLA-Permissive-2.0 for the Mozilla root
certificates in `webpki-roots`. Notably:

- **[GPUI](https://github.com/zed-industries/zed)** (Zed Industries; Apache-2.0, as `gpui-pre`) with
  **[GPUI Kit](https://github.com/longbridge/gpui-kit)** and gpui-component (Longbridge; Apache-2.0): the desktop UI.
- **[SDL3](https://libsdl.org)** (zlib licence, Copyright (C) 1997-2026 Sam Lantinga), as built for webOS by the webOS
  Homebrew project ([SDL-webOS](https://github.com/webosbrew/SDL-webOS) `release-3.4.16-webos.6`): the TV UI, linked
  statically into the TV app. When SDL3 does not start, the app falls back to the TV's own **SDL2** (zlib), loaded at
  run time. Text on the SDL3 path is drawn by **fontdue** (MIT OR Apache-2.0 OR Zlib), JPEG and PNG artwork decoded by
  **zune-jpeg** (MIT OR Apache-2.0 OR Zlib) and **png** (MIT OR Apache-2.0).
- **[OpenH264](https://github.com/cisco/openh264)** (BSD-2-Clause, Copyright (c) 2013, Cisco Systems): decodes the scrub
  preview's keyframes in both apps, compiled from source by the **openh264-sys2** crate (BSD-2-Clause), decoder only.
  H.264 is patented, and Cisco's royalty-free patent licence covers only the OpenH264 binaries Cisco builds and
  distributes. These apps build it from source, so that licence does not apply: Justin's DR is for personal use.
- **[webOS Homebrew](https://www.webosbrew.org)** and its Homebrew Channel: root access and installing native apps on the TV.
- **[GStreamer](https://gstreamer.freedesktop.org)** (LGPL-2.1+, used through gstreamer-rs, MIT/Apache-2.0) on Linux;
  **AVFoundation** on macOS (the system's).
- **[rustls](https://github.com/rustls/rustls)** and **[ureq](https://github.com/algesten/ureq)**: HTTPS. RustCrypto's
  `aes`, `cbc` (MIT OR Apache-2.0; AES-128 HLS: the TV's decrypting proxy and both apps' scrub previews) and `aes-gcm`
  (the desktop's sealed login).
- `tiny_http`, `m3u8-rs`, `jiff`, `qrcodegen`, `serde`, `url`, `libloading`; on the desktop `objc2`, `keyring`,
  `souvlaki` (MPRIS), `keepawake`, `dirs`, and, in the tests, `insta` and `proptest`.
- **[Bun](https://bun.sh)**, **[Zig](https://ziglang.org)** and **cargo-zigbuild** build the TV app's IPK;
  **cargo-packager** packs the desktop app.

The licence notices of the compiled-in libraries that ask for them in binary distributions (OpenH264's BSD-2-Clause,
SDL3's zlib licence, and the MIT text of the crates named above) are in
[THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt), which ships inside the TV app's IPK (next to its binary) and the
macOS app (`Contents/Resources/THIRD-PARTY-NOTICES.txt`).
