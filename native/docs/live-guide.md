# Live TV and guide: non-UI layer

Pure Rust, no drawing, no clock, no network inside the models. Ports of `src/dr/api/dr.ts`,
`src/dr/views/live.ts`, `src/dr/views/guide.ts`, `src/dr/player/live-player.ts` and the live parts of
`src/dr/main.ts`. Declared in `main.rs` as `mod api; mod danish_time; mod live;` (all `#[allow(dead_code)]`
until the UI uses them). 122 host tests (`cargo test --release`), all on synthetic fixtures.

Units: times are `i64` ms since the epoch. Sizes in `guide.rs` / `nav.rs` are the web app's 1280x720 layout units;
`api::schedules::px(n)` / `LAYOUT_SCALE` (1.5) convert to the 1920x1080 canvas. Every time-dependent call takes
`now_ms` (use `danish_time::now_ms()`), so the UI owns the clock and the 30 s tick.

## Threading

- **Network calls block.** `api::schedules::{fetch_channels, channels, fetch_schedules, fetch_guide}` and
  `ScheduleRequest::fetch` run on a worker thread, never on the UI thread. `Net`, `GuideCache` are `Clone + Send + Sync`.
- Everything else (`LiveState`, `LiveNav`, `Guide`, `actions`, `player`) is plain data: owned by the UI thread, fed
  with results the workers send back over a channel.

## Modules

### `danish_time`
`danish_clock(ms)`, `danish_when(ms, now)` ("i dag kl. 19:25", "torsdag 29. okt. kl. 20:45"), `danish_time(ms)`,
`danish_offset(ms)`, `from_danish_local(y,m,d,h,mi)`, `danish_day_start(ms)`, `parse_iso`, `progress`,
`format_duration`, `clock`, `utc_date`, `utc_hour`, `now_ms`. DST rule is the web app's (last Sunday of March/October,
01:00 UTC); tested at both transitions (clock marks, day lengths 23/25 h, ambiguous and missing local times).

### `api::schedules`
- Types `Channel`, `Programme`, `Schedules = HashMap<channel id, Vec<Programme>>` (sorted by start).
- `fetch_channels(&F: Fetch)` (list 155156 + DRTV Ekstra 192100 appended if absent), `channels(&Net)` (error on empty;
  `dr::channels` re-exports it, so `main.rs` is unchanged), `fetch_schedules(f, ids, from_ms, hours)`,
  `fetch_guide(f, &GuideCache, id, now, GUIDE_HOURS) -> Arc<Vec<Programme>>` (30 min cache by URL; compare with
  `Arc::ptr_eq` to see whether it changed), `keep_running`, `now_and_next`, `on_air`, `time_range`, `next_line`.
- `trait Fetch { fn text(&self, url) -> Result<String, String> }` implemented for `Net`; tests use a fake.
- Images: `image_url(url, w, h, ImageFormat)`, `tile_image_url(url, layout_w, layout_h)`, `logo_url(&c, layout_size)`.
  **`TILE_FORMAT` is WebP** (as the web app); if the TV's SDL2_image cannot decode WebP, change that one constant to `Jpg`.
- Saved copy in the web app's `live` key format: `Channel::to_json/from_json`, `schedules_to_json/from_json`.
- Deviation: a schedule entry whose dates do not parse is dropped (the TS would keep a NaN programme).

### `live::state::LiveState` (the Live data, `main.ts` + `live.ts` texts)
- Refresh cycle: UI tick every `next_tick_delay(now)` ms → `if state.needs_schedule_refresh(now)` →
  `let req = state.begin_schedule_refresh(now)?` → worker: `req.fetch(&net)` → UI: `state.apply_schedules(result, now)`
  (a failed fetch changes nothing) → `state.to_saved(now)` to persistence. "Programme ended → refresh" is
  `programme_ended` (once per ended last programme), inside `needs_schedule_refresh` along with the 5 minute rule.
  Channels: worker `fetch_channels`, UI `set_channels`. First refresh `LIVE_START_MS` after start. `restore(&saved)` on start.
- Draw data: `rows(now) -> Vec<ChannelRow>` (name, logo, now title, time, `show_bar`, `progress_pct`, next line, preview
  image) and `preview(index, now) -> PreviewInfo` (image, title, "DR1  ·  13:05 – 13:45", text); `programme_when`.
- `channel_for_digit(n)` (keys 1-4), `channel_index(id)`, `on_air`, `set_guide(id, arc) -> changed`.

### `live::nav::LiveNav` (Live screen focus: list / "MERE" / shelf)
Keys: `on_key(&state, Key, now) -> KeyOutcome { handled, effect }`, effects `Play(i)`, `Programme(i, p)` (OK on a shelf
tile → `actions::pick_programme`), `More(i, p)` (blue/HOLD/OK on MERE → `actions::more_about`). `handled == false`
means "pass up" (Up from the first channel goes to the menu).
Lifecycle: `set_data`, `show`, `hide() -> PreviewCmd::Stop`, `set_focused`, `set_focus`, `refresh` (every tick).
Preview debounce (150 ms): frame loop `if nav.poll_preview(now) { let o = nav.preview_now(&state, now); }` →
`o.command` is `Play(i)` / `Stop` for the media player, `o.guide_for` a channel whose guide to fetch (cached, cheap) →
`state.set_guide`, then `nav.guide_arrived`. Player reports → `set_preview_running(i, bool)` (hides the thumbnail).
The UI measures whether the description is cut short and tells `set_description_cut(bool)` (shows "MERE").
Drawing reads: `focus()`, `zone()`, `row_focused(i)`, `more_focused()`, `first_visible_row()`, `shelf_view()`
(tiles with x, visible, focused, load_image; strip offset; "Tidligere"/"Næste" heads), `shelf_slides()`.

### `live::guide::Guide` (EPG grid)
`show/hide/update(&state, now)` (update every tick and whenever channels, schedules or a guide change; rebuilds only
when needed, returns `Update { rebuilt, focus_moved }`), `set_focus(row)`, `on_key(Key, now) -> GuideKey`
(effects `Programme(row, p)` / `More(row, p)`), preview as above (`poll_preview`, `preview_now -> GuidePreview { image_url,
command }`, `set_preview_running`). Drawing reads: `rows()` (`programmes`, `now_at`), `x(ms)`, `cell_box(&p)`,
`head_marks()` (x, Danish "hh:mm"), `now_line_x(now)`, `now_line_height()`, `plane_offset()` (window), `pinned()`
(titles padded to the window edge), `info(now)` (text above the grid), `cell_focused(row, cell)`. Fetch every channel's guide
with `fetch_guide` on show and per tick (cache makes it cheap), `state.set_guide`, then `guide.update`.

### `live::actions` (data the UI performs)
`programme_actions` / `pick_programme` / `more_about` (panel: logo, meta with "om N min", title, text or `NO_TEXT`, buttons
"Afspil" / "Se live" / "Se fra start" / "Se {kanal} nu"), `toast_airs`, `open_event(title, &LiveEvent, channels, now)` →
`WatchLive(i) | PlayRecording{vod_id} | Toast(text)`, `LiveEvent::from_raw`, `open_channel_item`, `is_channel_item`.
**Start over** (`start_over(&p, &channel) -> Option<StartOver>`): there is no separate stream URL. DR serves the running
programme from the channel's live archive as an on-demand item: the VOD player resolves `item.id` like any title
(`/account/items/{id}/videos`, the version's TS-HLS stream, growing while it airs), picks the variant for the wished quality
and **always starts at `from_s = 0`**, using `item.duration_s` (the guide length) as duration until the video has its own.
Needs a login (not logged in → open the account view, as `main.ts`). That resolution belongs to the VOD phase.

### `live::player` (live-player.ts decisions; the player is `media.rs`)
`variant_for(channel, &Wishes)`, `stream_for` → `StreamSource::Direct(url)` (DR's subtitle/syn stream) or
`Master { url, max_height }` (feeds `Cmd::Play`), `Ladder { tune, on_error }` (stream → adaptive master → backup →
`GiveUp`; special stream fails → plain with toast "… virker ikke lige nu på X."), `on_stall(again)`,
`zap_target(&state, current, ±1, now)` (skips off-air DRTV Ekstra), `osd(c, list, now, gave_up)` (info bar content),
`menu_entries(c, variant, now_programme)`, `player_key(Key, gave_up, osd_shown, osd_asked)`. `Wishes` is a local stand-in
for choices.ts: replace with the settings phase's type when it lands.

## Left for the UI phase
Scancode → `live::Key` mapping; drawing; the preview video box placement (`media.rs` into the exported window);
timers (tick, 150 ms preview — `poll_preview` is meant for the frame loop); worker threads and result channels;
toasts/panel widgets; persistence of the `live` key and settings wishes; image loading; the on-demand player for
`StartOver` / `PlayOnDemand`; hide/unhide app around players.
