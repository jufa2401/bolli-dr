# Bolli DR native: road to feature parity with the web app

The web app (`src/`, ~11.9k lines TypeScript, runs in WebAppMgr/Chrome 68) is the spec. The native app
(`native/`, Rust, armv7 glibc 2.28, SDL2 from the TV) must do everything it does. Tick items off here as they
land on the TV, with the commit that did it.

## Architecture (decided)

- **Video:** the TV's media server (`com.webos.media` load → wait `loadCompleted` → play) into an SDL exported
  video window (`src/media.rs`, `src/luna.rs`). The Luna client must register as `com.webos.media.client.*`
  (the role file refuses anonymous callers). Do NOT `play` before `loadCompleted`. NDL frame feeding
  (`player.rs`, `ndl.rs`, `ts.rs`, `aac.rs`) is the dead fallback (choppy B-frame video in low-delay mode).
- **UI:** SDL2 renderer, transparent where video shows; text via SDL2_ttf with LG's fonts
  (`/usr/share/fonts/LG_Smart_UI-{Regular,SemiBold}.ttf`); images via the TV's SDL2_image (dlopen, like SDL2).
  All libraries are dlopened at run time (`src/sdl.rs`); nothing is linked.
- **Data:** DR's API (`https://production-cdn.dr-massive.com/api`, `device=web_browser&lang=da`), port of
  `src/dr/api/*.ts`. HTTP via `src/net.rs` (rustls). Persistent state: a JSON file in the app's data dir
  (the web app's versioned localStorage keys).
- 1920x1080 logical canvas.

## Checklist

### Core / shell
- [x] App launch, window, fonts, remote keys, Back exits (0.1)
- [x] Live channels from DR's list 155156, zap CH+/CH−/arrows/digits (0.3)
- [ ] View stack + focus model (rows of tiles, menu column), `push/popView/back` like `main.ts`
- [ ] Theme (`dr/ui/theme.ts`): colours, sizes, tile/row layout (`dr/ui/tile.ts`, `dr/ui/row.ts`)
- [ ] Image loading + cache (tile artwork), async with placeholders
- [ ] Section menu (Forside, Live, Guide, Søg, Konto, Indstillinger) — `main.ts` `section/switchSection`
- [ ] Key help overlay (`dr/ui/keyhelp.ts`), colour keys (`colourKeys`, `applyRemote`)
- [ ] Toasts / status (`ui/status.ts`), network-down handling (`core/network.ts`)
- [ ] Screensaver (`core/screensaver.ts`)
- [ ] Hide/unhide app (relaunch keeps state), `freshStart`

### Pages (`dr/views/page.ts`, `grid.ts`, `api/catalog.ts`, `api/cache.ts`)
- [ ] Front page `/` and any page path (`/page?path=`), rows of lists, 5-min cache
- [ ] Grid view for a whole list (paged `/lists/<id>`)
- [ ] Category pages (`/kategorier`), seasons/series (`/saeson/...`, `/program/...`)

### Detail + VOD (`views/detail.ts`, `player/vod-player.ts`, `api/playback.ts`, `player/choices.ts`)
- [ ] Detail view: art, title, description, actions (play, start over, more episodes, bookmark)
- [ ] Episode list / seasons
- [ ] VOD playback via media server: resolve stream (`/videos?`, `playback.ts`), AES-128 HLS, DRM → "only DR" message
- [ ] OSD: progress, pause/play, seek ±, jump, time display (`player/osd.ts`)
- [ ] Player menu: quality, audio track, subtitles (`player/menu.ts`, `choices.ts`)
- [ ] Subtitles (WebVTT) rendered on the overlay (`player/subtitles.ts`)
- [ ] Resume position, mark watched (`/account/profile/watched`), next episode (`/next?`)
- [ ] Related (`/related?`)

### Live (`views/live.ts`, `player/live-player.ts`, `views/guide.ts`)
- [ ] Live view: channel strip with now/next from `/schedules?`, preview channel
- [ ] Start over / restart programme on live channels where DR allows
- [ ] Programme ended → refresh, clock
- [ ] Guide (EPG grid), open programme / event from guide

### Search (`views/search.ts`)
- [ ] On-screen keyboard, `/v2/search?`, results rows

### Account (`api/auth.ts`, `views/account.ts`, `ui/qr.ts`)
- [ ] Device login: `/device/authorize`, QR code + code, poll `/token`, `/authorization/exchange|refresh`
- [ ] Profile, bookmarks (Min liste), watched/continue watching, recommendations
- [ ] Log out

### Settings (`views/settings.ts`)
- [ ] All settings in the web app (port each), persisted

## Working on it

- Build: `cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.28` (PATH needs zig, see
  `~/workspace/bolli-dr-harness/bolli_helpers.py` (serves IPKs from that dir on :8977)), package `bun scripts/package.ts`, install via HBC.
  Helpers: `build_native()`, `install_native()` in that file.
- TV: `~/bin/tv` (install, launch, close, keys, shot, run, sh). Log: `/tmp/bolli-native.log` on the TV.
  Screenshots don't show the video plane.
- Don't leave the TV in a different state: note the foreground app first, restore it after.
- Unit-test pure logic (`cargo test --release`), commit per feature on `jf/native`, push.
