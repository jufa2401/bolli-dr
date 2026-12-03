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
- [x] View stack + focus model (rows of tiles, menu), `push/popView/back` like `main.ts` (0.4.0, e368c6f; pending TV test)
- [x] Theme (`dr/ui/theme.ts`): colours, sizes, tile/row layout (`dr/ui/tile.ts`, `dr/ui/row.ts`) (b5ac009; pending TV test)
- [x] Image loading + cache (tile artwork), async with placeholders (80e87ee, b5ac009; pending TV test)
- [x] Section menu (Forside, Live, Guide, Søg, Konto, Indstillinger) — `main.ts` `section/switchSection` (e368c6f;
  Guide/Søg/Konto/Indstillinger say "Kommer snart."; pending TV test)
- [ ] Key help overlay (`dr/ui/keyhelp.ts`), colour keys (`colourKeys`, `applyRemote`)
- [ ] Toasts / status (`ui/status.ts`), network-down handling (`core/network.ts`)
- [ ] Screensaver (`core/screensaver.ts`)
- [ ] Hide/unhide app (relaunch keeps state), `freshStart`

### Pages (`dr/views/page.ts`, `grid.ts`, `api/catalog.ts`, `api/cache.ts`)
- [x] Front page `/` and any page path (`/page?path=`), rows of lists, 5-min cache (8e6e472, e368c6f; pending TV test).
  Not yet: the page kept for the next start (needs `api/store.rs`), `prefetchSoon` (detail pages), the login's rows
- [x] Grid view for a whole list (paged `/lists/<id>`) (e368c6f; pending TV test)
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
- [ ] Live view: channel strip with now/next from `/schedules?`, preview channel. (Phase A: the Live section plays
  full screen with the channel bar; playback starts when Live shows and is unloaded when it is left; pending TV test)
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

## UI API (how a phase plugs in a screen)

Code: `src/app.rs` (the shell, = `main.ts`), `src/ui/` (framework), `src/views/` (screens), `src/api/` (DR's API).

- **A screen** implements `ui::view::View` (= `core/view.ts`): `draw(ctx)` every frame it is in front,
  `key(ctx, Key) -> bool` (true = used; unused keys go to the shell: Up at the top of a section goes to the menu,
  Back pops / goes to Forside / exits, digits 1-4 channels, 5 Live), and optional `update(ctx)` (every loop turn
  while in front: poll jobs, timers), `show/hide`, `at_top`, `menu_hidden`, `set_focused` (false while the menu has
  focus: draw no focus), `transparent` (true: the surface is cleared see-through, the video plane shows), `retry`
  (OK after a failed load).
- **Opening things**: a view never touches the stack itself; it queues an `Action` with `ctx.act(..)`:
  `Action::Push(Box::new(MyView::new(..)))` puts a screen on top, `Action::Back`, `Action::Open(item)` (the shell's
  `open_item`, = `openItem`: grid / channel / link page / detail; detail pages currently toast "Programsider kommer
  snart." — the VOD phase replaces that branch in `App::open_item` with a push of its DetailView),
  `Action::Zap(index)` (live channel), `Action::Toast(text)` / `ctx.toast(text)`.
- **A new section**: add it to `SECTIONS` and `App::section()` in `app.rs` (built on first visit, kept alive).
- **Background work**: `let p = ctx.jobs.run(move |net| api::...(net, ..))` returns a `jobs::Pending<T>`; poll it
  in `update` (`p.poll() -> Option<Result<T, String>>`). API GETs go through `api::cache::cache().cached(url, ttl,
  map, load)`. The loop sleeps (`SDL_WaitEventTimeout` 50 ms) when nothing moves: a finished job wakes it
  (`jobs::wake()`), and an animation must call `ctx.animate(duration)` to keep frames coming.
- **Drawing** (`ctx.gfx`, 1920x1080 screen px; the web app's 1280x720 sizes x1.5, constants in `ui/theme.rs`):
  `fill`, `round_fill(rect, radius, colour)`, `round_ring` (focus ring), `round_corners` (rounds an image on a plain
  ground), `gradient_v/h`, `image(tex, rect, alpha)`, `text(font, s, x, y, colour) -> width`, `text_in` (centred in a
  line box), `measure`, `fit` (ellipsis), `wrap(font, s, w, max_lines)`. Fonts: `gfx::font(size, bold)` (LG Smart
  UI Regular/SemiBold), theme constants `F_*`. Colours: `gfx::white(a)`, `black(a)`, `rgba(..)`.
- **Images**: `ctx.images.get(url) -> Option<(tex, fade)>` in draw (queues it, newest first), `prefetch(url)` for
  what comes next; `file://` paths work too. URLs from `theme::tile_image`, `theme::banner_image`,
  `catalog::image_url(src, w, h, format)` (JPEG; PNG for logos with transparency).
- **Tiles and rows**: `ui::tile::draw_tile(ctx, item, kind, x, y, focus 0..1, alpha)`; `ui::row::RowView` (a row
  that loads its items, scrolls and lifts the focused tile); `ui::anim::Anim` for transitions.
- **Live**: `ctx.live` (`LiveState`: channels, index, the media server's `Status`). The shell plays while the Live
  section is in front (`App::sync_video`) and sends `Cmd::Stop` when it is left; a full-screen player for other
  sections would extend `sync_video`.

## Working on it

- Build: `cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.28` (PATH needs zig, see
  `~/workspace/bolli-dr-harness/bolli_helpers.py` (serves IPKs from that dir on :8977)), package `bun scripts/package.ts`, install via HBC.
  Helpers: `build_native()`, `install_native()` in that file.
- TV: `~/bin/tv` (install, launch, close, keys, shot, run, sh). Log: `/tmp/bolli-native.log` on the TV.
  Screenshots don't show the video plane.
- Don't leave the TV in a different state: note the foreground app first, restore it after.
- Unit-test pure logic (`cargo test --release`), commit per feature on `jf/native`, push.
- Phase A (0.4.0) was built and unit-tested on the host only: the TV was off limits at the time, so every Phase A
  item above is "pending TV test" (screenshots of Forside + grid, and a log of live playing after going back to Live).
- The TV's SDL2_image is 2.0.x (`libSDL2_image-2.0.so.0.0.1`); its WebP loader is not built in ("WEBP images are not
  supported"), so artwork is requested as JPEG (`Format='jpg'`), as the web app does on old engines.
- Memory: the TV showed ~330 MB available (swap in use); artwork textures are capped at 64 MB (a 1080p banner is
  6.5 MB, a tile 0.3 MB), least recently drawn first.
- Image requests and eviction age by drawn frames, not loop turns: the loop sleeps while idle, and a visible image
  must not count as stale because nothing was drawn.
- DR's front page sends most rows without items (`next` = `/lists/<id>?page_size=24&page=1&sub=Anonymous`); the row
  fetches them when it comes within two screens. `cargo test --release -- --ignored` checks the port against DR's
  live API from the Mac.
