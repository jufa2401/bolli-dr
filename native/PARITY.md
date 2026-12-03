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
  Konto/Indstillinger say "Kommer snart."; Live and Guide (2e23ba9) and Søg (d2d1421) are built; pending TV test)
- [x] Key help overlay (`dr/ui/keyhelp.ts`: `ui/keyhelp.rs` draws `misc::keyhelp::HelpContent`, both remotes) and colour keys / key
  routing (`App::route_global` = `route` of main.ts up to the panel: colour keys off, help takes keys, GUIDE, red = fresh start,
  green = Mit indhold (`/mit-indhold` key page; logged out: the Konto section, TODO log in then on), yellow = Søg, 8/9 =
  Dokumentar / Nyheder key pages) (d2d1421; pending TV test). Not yet: the GUIDE and LIST scancodes (unmeasured: add arms to
  `Key::from_sdl` once `tv keys` shows them, until then the help opens via `Action::KeyHelp` only), a held OK (needs key-up
  events), `applyRemote`/Settings (settings phase), the info panel (account phase)
- [x] Toasts (`misc::toasts::Toast`, single slot 3.5 s, frosted look as `#toast`; `ctx.toast` / `Action::Toast`) and network-down handling
  (`shell.rs` system thread subscribes `com.palm.connectionmanager/getStatus` + 2 s recheck while offline; "Ingen
  internetforbindelse" screen over the app, Back leaves; online again refetches the channels) (d2d1421; pending TV test: whether the
  app's bus name may call the connection manager, see the `net:` log lines). Not yet: `StatusBoard` retry on network back (views keep
  their own `LoadStatus`), `visible()` recheck on app unhide
- [x] Screensaver (`core/screensaver.ts`): `shell.rs` registers `registerScreenSaverRequest` under a unique client name and answers
  each request `ack = !watching` (watching = media status "spiller"), cancels on exit (d2d1421; pending TV test: `screensaver:` log lines)
- [ ] Hide/unhide app (relaunch keeps state), `freshStart`

### Pages (`dr/views/page.ts`, `grid.ts`, `api/catalog.ts`, `api/cache.ts`)
- [x] Front page `/` and any page path (`/page?path=`), rows of lists, 5-min cache (8e6e472, e368c6f; pending TV test).
  Not yet: the page kept for the next start (needs `api/store.rs`), `prefetchSoon` (detail pages), the login's rows
- [x] Grid view for a whole list (paged `/lists/<id>`) (e368c6f; pending TV test)
- [ ] Category pages (`/kategorier`)
- [x] Seasons/series/episode pages (`/saeson/...`, `/episode/...`, `/program/...`): the detail view below (03cfd65; pending TV test)

### Detail + VOD (`views/detail.ts`, `player/vod-player.ts`, `api/playback.ts`, `player/choices.ts`)
Phase B, 0.5.0, built and unit-tested on the host only (the TV was off limits): every item is "built, pending TV test".
- [x] Detail view: backdrop, title, meta line, description, Afspil / "Afspil afsnit N", zones with Up/Down (`views/detail.rs`,
  03cfd65; pending TV test). The web app has one button; resuming is automatic (toast "Fortsætter fra ..."), "Start forfra" is in
  the player menu. Not yet: "Log ind for at afspille" (playing needs no login here, DR answers `/items/<id>/videos` anonymously),
  the held-OK panel (`ui/actions.ts`; Google TV's remote only). LIST = add to Min liste: see the Account section
- [x] Episode list / seasons: the season's episodes as a row starting at the open episode, season tabs (fetched once the focus
  rests, 300 ms), progress bars from the resume store, the page's own rows (03cfd65; pending TV test)
- [x] VOD playback via media server: `/videos?` → `choose` → DRM check of the master (`check_hls`) → `Cmd::PlayVod`, next stream
  (HLS, MP4, archive) on a media error, "Denne titel kan kun ses i DR's egen app." for DRM (03cfd65; pending TV test — whether the
  media server plays DR's fMP4 master with its separate audio is the big unknown, see `docs/vod.md` "Unverified")
- [x] AES-128 HLS via local decrypting proxy (`hlsproxy.rs`: 127.0.0.1, decrypts DR's `/encrypted/` fMP4 HLS per segment, init section clear; the media server alone fails with "AV Type Not Founded") (built, pending TV test)
- [x] OSD: title, progress bar with seek marker, elapsed/duration, keys line, quality tag, description on Up/Blue, auto-hide 5 s
  (stays while paused / seeking / at the end / on a problem / menu open) (`ui/osd.rs`, b1913f4 + 03cfd65; pending TV test)
- [x] Seek: Left/Right ±10 s, ±30 s on presses closer than 300 ms, added up, sent at once (`vod::SeekKeys`); OK pause/play; the
  position between the media server's reports is carried on by the clock (03cfd65; pending TV test)
- [x] Player menu: Undertekster, Tilgængelighed (where DR has versions), Start forfra, Næste afsnit, Gå til programsiden
  (`ui/pmenu.rs`; pending TV test). No quality group: the web app has quality in Indstillinger only
- [x] Subtitles (WebVTT) on the overlay: `SubtitleTrack::text_at_ms`, each line on a dark box, raised above the bar while it shows
  (`ui/subs.rs`; pending TV test)
- [x] Resume position (30 s / last minute rules), watched at the end or within the last minute (`playstate.rs`: `StoreResume`, the 300
  latest titles in the store's `resume` key, filled from DR's `/account/profile/watched` when logged in) (3b3edaa; pending TV test)
- [x] Next episode: DR's `/items/<id>/next` (works logged out), else the next in the season; end card with a 10 s countdown, OK
  plays now (pending TV test). Across a series' last episode only DR's answer counts
- [x] Reporting the position to DR with the login (`playstate::report_to_dr` = `Account::report_position`, profile token, renewed after a
  401; "Se videre" is fetched again on every screen once the player has closed) (3b3edaa, 749ff9a; pending TV test)
- [x] Related (`/related?`): logged in, `catalog::get_related` asks DR's non-CDN host with the login (3b3edaa; pending TV test; logged out
  DR still answers 401, so no suggestion shows). Playback lookups logged in: `/account/items/<id>/videos` with the account token
  (`session::LoginSession`), anonymous `/items/<id>/videos` otherwise (3b3edaa)

### Live (`views/live.ts`, `player/live-player.ts`, `views/guide.ts`)
Built on the host only (no TV access): every item is "built, pending TV test", see `docs/live-guide.md` "The UI layer".
- [x] Live view: channel list with logos, now/next + progress from `/schedules?`, preview of the focused channel in the box
  (150 ms debounce, `Cmd::Play` into the exported video window moved to the box), thumbnail until the picture runs, "MERE"
  panel (+ blue key), the shelf of earlier/coming programmes, DRTV Ekstra off-air text (`views/live.rs`, `views/livehub.rs`,
  `views/live_panel.rs`, 2e23ba9; pending TV test: placing the exported window with `SDL_webOSSetExportedWindow(id, full,
  box)`, that the video scales into the box)
- [x] Full-screen live player: info bar on zap/OK/Up, CH+/CH− (skips off-air), number keys 1-4, menu (subtitles, DR1syn,
  Se fra start, Gå til programsiden), fallback ladder, "Kanalen kan ikke afspilles lige nu" (`views/live_player.rs`, 2e23ba9;
  pending TV test). Not ported: the stall watch
- [x] Start over / restart programme on live channels: `StartOver` → the VOD player at 0 (`VodPlayerView::starting_at`, 2e23ba9;
  pending TV test; no login gate yet, account phase)
- [x] Programme ended → refresh, clock: `LiveHub` tick (30 s +1 s), 5-minute and programme-ended refresh, `live` key saved/restored
  (2e23ba9; pending TV test)
- [x] Guide (EPG grid), open programme / event from guide: time grid, now line, window slide, pinned titles, preview,
  OK = pick (toast when it airs / live / on demand), blue = panel (`views/guide.rs`, 2e23ba9; pending TV test)
- [x] Schedules' image format follows `catalog::set_webp` (`schedules::tile_format`, 2e23ba9)

### Search (`views/search.ts`)
- [x] On-screen keyboard (æøå, Slet/Ryd/Mellemrum), query line, debounced `/v2/search?` on a worker, A–Å letter row before two
  characters, results as rows (Serier / Film / Programmer og afsnit), status texts, OK opens via `Action::Open` (`views/search.rs`,
  d2d1421; pending TV test). Not yet: LIST on a result (logged in: toast "Min liste kommer snart.", wire `Account::list_key` in the
  account phase), held OK, voice (the TV cannot listen)

### Account (`api/auth.ts`, `views/account.ts`, `ui/qr.ts`)
Phase UI-account, built and unit-tested on the host only (no TV, no real DR account): every item is "built, pending TV test".
- [x] Device login in the Konto section (`views/account.rs`): code, URL text, QR drawn from `qr.rs` rects, countdown, "Ny kode", expiry /
  denied / error texts, a code reused when coming back within its minutes (`Auth::resume_login`); the saved session is renewed at
  start and hourly (`keep_alive`); DR ending the login toasts `auth::text::ENDED` (749ff9a; pending TV test)
- [x] Logged in: profile name, "Mit indhold" (`/mit-indhold`), "Min liste" and "Se videre" as grids, "Log ud" (second OK within 4 s)
  (749ff9a; pending TV test). Forside gets the login's rows (`/page` from DR's non-CDN host: Se videre, Min liste, recommendations,
  "Se alle" for the user's lists), rebuilt on `LoginChanged`; rows refetch on `RefreshPersonal` (3b3edaa, 749ff9a; pending TV test)
- [x] Min liste: a "Tilføj til Min liste" button next to Afspil on the detail page, and LIST on a tile (detail, page, grid), 0 twice on a
  "Se videre"/"Min liste" tile removes it, tiles come and go on every screen (`PersonalEvent::ListChanged`) (749ff9a; pending TV test).
  Not yet: LIST's SDL scancode is unmeasured (`Key::List` is never produced; run `tv keys` and add it to `Key::from_sdl`), the held-OK panel
- [x] Persistence at start: `session::init()` opens the store (`$BOLLI_DATA_DIR` / `$HOME/.local/share/bolli-dr-native`; TV persistence
  across restart and reboot unverified, see `docs/account.md`), wishes and resume positions are store-backed (3b3edaa)

### Settings (`views/settings.ts`)
- [x] Indstillinger section (`views/settings.rs`): Live-siden, Fjernbetjening (incl. "Vis fjernbetjeningen": toasts "kommer snart" until
  the key help overlay exists), Farveknapper (LG remote only), Undertekster, Tilgængelighed, Kvalitet, Tema, Om; saved at once in the store
  (the players read the same wishes); Live-siden rebuilds the Live section (749ff9a; pending TV test)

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
- **A full-screen player / media commands**: `ctx.media(Cmd::..)` sends to the media server at once (same queue as the shell's live
  commands, so order is kept); read `ctx.live.status` (state, position/duration ms, paused, ended, error). A player view is
  `transparent()`, pushes with `Action::Push`, starts in `show()` and sends `Cmd::Stop` in `hide()` (the shell pops it on Back).
  The shell's `push` runs `sync_video` (stops Live) *before* the new view's `show`, so a player that starts in `show` is not
  stopped by it. `Status` can be stale right after a command (the media thread picks it up within 20 ms): `views/player.rs`
  `Gate` waits for `state == "indlæser"` (or 1.5 s) before it believes `ended`/`position`.
- **Shared widgets**: `ui/widgets.rs` (`ButtonRow`, `draw_button`, `draw_bar` with a seek marker, `draw_check`), `ui/pmenu.rs`
  (`PlayerMenu<T>`: groups, check marks, scrolls when long; pick returns your id), `ui/osd.rs` (`OsdTimer`, `OsdContent`,
  `osd::draw`, bottom-anchored `layout`), `ui/subs.rs` (cue text on boxes, raise above the bar). Detail: `DetailView::new(path)`
  (`View::path()` lets the shell skip opening a page already in front); player: `VodPlayerView::new(item, playlist)`.
  `RowView::set_focus(ctx, i)` focuses a tile without the scroll animation.
- **Play state**: `playstate.rs`: the user's wishes (subtitles, access, quality; in memory, TODO settings/`store.rs`), the resume
  store, the playback cache, `report_to_dr`.
- **Shell pieces** (`src/shell.rs`, `ui/keyhelp.rs`, `ui/overlays.rs`): `ctx.toast(text)` raises the single-slot toast (also from
  players); `Action::KeyHelp` opens the key help (Indstillinger › Fjernbetjening); `shell::logged_in()` reads the saved session;
  `views::search::searcher().clear()` on login/logout; `Key::misc()` maps the shell's key to `misc::keymap::Key`.
- **Live**: `ctx.live` (`LiveState`: channels, the media server's `Status`, `video` = where the video window shows). The
  live data and stream are the shared `LiveHub` (`views/livehub.rs`); the Live and Guide views play their preview through
  it, `LivePlayerView` full screen, and `App::sync_video` sends `Cmd::Stop` when none of them is in front.

## Working on it

- Build: `cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.28` (PATH needs zig, see
  `~/workspace/bolli-dr-harness/bolli_helpers.py` (serves IPKs from that dir on :8977)), package `bun scripts/package.ts`, install via HBC.
  Helpers: `build_native()`, `install_native()` in that file.
- TV: `~/bin/tv` (install, launch, close, keys, shot, run, sh). Log: `/tmp/bolli-native.log` on the TV.
  Screenshots don't show the video plane.
- Don't leave the TV in a different state: note the foreground app first, restore it after.
- Unit-test pure logic (`cargo test --release`), commit per feature on `jf/native`, push.
- Phase B (0.5.0, detail + VOD player) was built and unit-tested on the host only as well; the checks that matter on the TV:
  a title plays (log lines `vod <id>: ...`, `load`, `loadCompleted, play`), seek/pause/resume, subtitles in time, Back returns
  to the detail page, Live still plays after leaving the player. `cargo test --release -- --ignored` resolves a real episode
  (`live_episode_resolves_to_a_playable_stream`).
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
