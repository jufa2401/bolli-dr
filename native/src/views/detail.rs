//! Detail page for a programme, film, episode or season (src/dr/views/detail.ts). A season shows its series
//! title, season tabs and its episodes as a row; an episode shows its own title and its season the same way, the
//! row starting at it. The page's own rows follow below. Up/Down move between zones (buttons, seasons, each row),
//! Left/Right within one. Resting focus fetches ahead: on Afspil or an episode, the playback info (so OK starts
//! at once); on the season tabs, the page of the season chosen (once the focus rests).
//!
//! Min liste: LIST adds the focused title (the page's own on the buttons), and a button next to Afspil does the same
//! (the LG remote's LIST key has no measured scancode yet). Not yet: "Log ind for at afspille" (playing needs no
//! login here), a held OK's panel.

use crate::api::catalog::{self, Item, Page, Row, RowKind, Season, format_duration};
use crate::session::LoginSession;
use crate::jobs::Pending;
use crate::playstate;
use crate::ui::anim::Anim;
use crate::ui::gfx::{black, rect, rgba, white};
use crate::ui::row::RowView;
use crate::ui::theme::*;
use crate::ui::view::{Action, Ctx, Key, View};
use crate::ui::widgets::{BUTTON_H, ButtonRow};
use crate::views::holdpanel::{OpenWith, hold_key};
use crate::views::page::LoadStatus;
use crate::views::personal::{ListActions, ListPlan, plan_list_key};
use crate::views::player::VodPlayerView;
use crate::vod;
use std::time::{Duration, Instant};

/// A season is fetched once focus rests on its tab
pub const SEASON_MS: u64 = 300;
/// A start is got ready once the focus rests this long on Afspil or an episode
pub const PREPARE_MS: u64 = 500;
const SCROLL: Duration = Duration::from_millis(300);

// The web app's detail layout x 1.5 (bolli.css .bd-detail-*)
const INFO_X: i32 = PAD;
const INFO_Y: i32 = 138;
const INFO_W: i32 = 960;
const TITLE_LINE: i32 = 84;
const TITLE_LINES: usize = 2;
const META_GAP: i32 = 18;
const META_H: i32 = 34;
const TEXT_GAP: i32 = 21;
const TEXT_LINE: i32 = 40;
const TEXT_LINES: usize = 3;
const BUTTONS_GAP: i32 = 42;
const SEASONS_Y: i32 = 618;
const SEASON_H: i32 = 51;
const SEASON_PAD: i32 = 27;
const SEASON_GAP: i32 = 12;
const ROWS_Y: i32 = 684;
const BACKDROP_H: i32 = 840;

/// Up/Down moves between these, top to bottom
#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Buttons,
    Seasons,
    Episodes,
    /// One of the page's own rows (index into `rows`)
    Row(usize),
}

/// The zones that exist, top to bottom
fn zones(has_seasons: bool, has_episodes: bool, shown_rows: &[usize]) -> Vec<Zone> {
    let mut out = vec![Zone::Buttons];
    if has_seasons {
        out.push(Zone::Seasons);
    }
    if has_episodes {
        out.push(Zone::Episodes);
    }
    out.extend(shown_rows.iter().map(|&i| Zone::Row(i)));
    out
}

/// The zone `delta` from `current`; None past either end
fn move_zone(zones: &[Zone], current: Zone, delta: i32) -> Option<Zone> {
    let at = zones.iter().position(|z| *z == current).unwrap_or(0) as i32;
    let next = at + delta;
    (next >= 0 && (next as usize) < zones.len()).then(|| zones[next as usize])
}

/// Where the info block's parts go: (title, meta, text, buttons) tops, bottom of the buttons
#[derive(Debug, PartialEq)]
struct InfoLayout {
    title_y: i32,
    meta_y: i32,
    text_y: i32,
    buttons_y: i32,
}

fn info_layout(title_lines: usize, text_lines: usize, has_meta: bool) -> InfoLayout {
    let title_y = INFO_Y;
    let meta_y = title_y + title_lines as i32 * TITLE_LINE + META_GAP;
    let text_y = meta_y + if has_meta { META_H } else { 0 } + TEXT_GAP;
    let buttons_y = text_y + text_lines as i32 * TEXT_LINE + BUTTONS_GAP;
    InfoLayout { title_y, meta_y, text_y, buttons_y }
}

/// The season tabs' left edges and widths from the text widths
fn season_tabs(text_widths: &[i32]) -> Vec<(i32, i32)> {
    let mut x = INFO_X;
    text_widths
        .iter()
        .map(|w| {
            let tab = (x, w + 2 * SEASON_PAD);
            x += tab.1 + SEASON_GAP;
            tab
        })
        .collect()
}

/// How far the tabs are scrolled left so the selected one is in view (a series with 19 seasons has more tabs than
/// the screen holds; the web app lets them run off the edge): its right edge stops at the right margin
fn tabs_scroll(tabs: &[(i32, i32)], selected: usize) -> i32 {
    tabs.get(selected).map(|(x, w)| (x + w - (W - PAD)).max(0)).unwrap_or(0)
}

fn is_season(item: &Item) -> bool {
    item.kind == "season" || item.kind == "show"
}

/// "Sæson 2  ·  8 sæsoner  ·  10 afsnit  ·  2024" for a season; "subtitle  ·  58 min  ·  2024" otherwise
fn meta_line(page: &Page, item: &Item, season: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if season {
        parts.push(format!("Sæson {}", if item.season_number == 0 { 1 } else { item.season_number }));
        if page.seasons.len() > 1 {
            parts.push(format!("{} sæsoner", page.seasons.len()));
        }
        parts.push(format!("{} afsnit", page.episodes.len()));
    } else {
        if !item.subtitle.is_empty() {
            parts.push(item.subtitle.clone());
        }
        if item.duration > 0 {
            parts.push(format_duration(item.duration));
        }
    }
    if item.year > 0 {
        parts.push(item.year.to_string());
    }
    parts.join("  ·  ")
}

/// What Afspil says: "Afspil", or for a season "Afspil afsnit 1"
fn play_label(season: bool, first: &Item) -> String {
    if season { format!("Afspil afsnit {}", if first.episode_number == 0 { 1 } else { first.episode_number }) } else { "Afspil".into() }
}

/// The episode a season's row starts at (`at`: its id; '' or unknown: the first)
fn episode_start(episodes: &[Item], at: &str) -> usize {
    episodes.iter().position(|e| e.id == at).unwrap_or(0)
}

/// How far the row's rows above the focused one lift the page (rows are `pitches` tall); 0 when the focus is above
fn lift(pitches: &[i32], focused: Option<usize>) -> i32 {
    focused.map(|f| pitches[..f.min(pitches.len())].iter().sum()).unwrap_or(0)
}

/// Gets a start ready once the focus has rested PREPARE_MS (the clock is the caller's, ms)
#[derive(Debug, Default)]
struct PrepareTimer {
    due: Option<u64>,
}

impl PrepareTimer {
    /// A key: starts the wait over
    fn touch(&mut self, now: u64) {
        self.due = Some(now + PREPARE_MS);
    }

    fn cancel(&mut self) {
        self.due = None;
    }

    /// True once, when the wait is over
    fn poll(&mut self, now: u64) -> bool {
        match self.due {
            Some(d) if now >= d => {
                self.due = None;
                true
            }
            _ => false,
        }
    }
}

/// The season tab chosen, fetched once the focus rests (a season already kept: at once)
#[derive(Debug, Default)]
struct SeasonPick {
    index: usize,
    due: Option<u64>,
}

impl SeasonPick {
    /// Moves to `index` (of `count`); false when it is not a different, existing tab
    fn select(&mut self, index: i32, count: usize, now: u64, kept: bool) -> bool {
        if index < 0 || index as usize >= count || index as usize == self.index {
            return false;
        }
        self.index = index as usize;
        self.due = Some(now + if kept { 0 } else { SEASON_MS });
        true
    }

    /// The tab to fetch, once the wait is over (running over the tabs fetches only the last one)
    fn poll(&mut self, now: u64) -> Option<usize> {
        match self.due {
            Some(d) if now >= d => {
                self.due = None;
                Some(self.index)
            }
            _ => None,
        }
    }
}

pub struct DetailView {
    path: String,
    pending: Pending<Page>,
    status: LoadStatus,
    base: Instant,
    item: Option<Item>,
    season: bool,
    title_lines: Vec<String>,
    meta: String,
    text_lines: Vec<String>,
    buttons: ButtonRow,
    /// What Afspil plays
    play_target: Option<Item>,
    seasons: Vec<Season>,
    season_tabs: Vec<(i32, i32)>,
    pick: SeasonPick,
    season_pending: Pending<(usize, Page)>,
    episodes: Option<RowView>,
    /// The page's own rows, under the episodes; they show once they turn out to have items
    rows: Vec<RowView>,
    zone: Zone,
    has_focus: bool,
    offset: Anim,
    prepare: PrepareTimer,
    prepare_job: Pending<()>,
    prefetch_seasons: Vec<Pending<()>>,
    started: bool,
    /// LIST, and the button next to Afspil: put it on Min liste
    actions: ListActions,
    /// The button that adds to Min liste (None: the page's item cannot go there)
    list_button: Option<usize>,
}

/// What the Min liste button says (the held-OK panel's label in the web app)
const LIST_LABEL: &str = "Tilføj til Min liste";

impl DetailView {
    pub fn new(path: &str) -> DetailView {
        DetailView {
            path: path.to_string(),
            pending: Pending::none(),
            status: LoadStatus::loading(),
            base: Instant::now(),
            item: None,
            season: false,
            title_lines: Vec::new(),
            meta: String::new(),
            text_lines: Vec::new(),
            buttons: ButtonRow::new(),
            play_target: None,
            seasons: Vec::new(),
            season_tabs: Vec::new(),
            pick: SeasonPick::default(),
            season_pending: Pending::none(),
            episodes: None,
            rows: Vec::new(),
            zone: Zone::Buttons,
            has_focus: true,
            offset: Anim::new(0.0),
            prepare: PrepareTimer::default(),
            prepare_job: Pending::none(),
            prefetch_seasons: Vec::new(),
            started: false,
            actions: ListActions::default(),
            list_button: None,
        }
    }

    /// What LIST acts on: the focused tile of an episode or page row, else the page's own item
    fn list_target(&self) -> Option<Item> {
        match self.zone {
            Zone::Episodes => self.episodes.as_ref().and_then(|e| e.focused().cloned()),
            Zone::Row(i) => self.rows.get(i).and_then(|r| r.focused().cloned()),
            _ => self.item.clone(),
        }
    }

    fn now_ms(&self, ctx: &Ctx) -> u64 {
        ctx.now.saturating_duration_since(self.base).as_millis() as u64
    }

    fn load(&mut self, ctx: &mut Ctx) {
        let path = self.path.clone();
        self.status = LoadStatus::loading();
        self.pending = ctx.jobs.run(move |net| catalog::get_page(net, &path));
    }

    fn render(&mut self, ctx: &mut Ctx, page: Page) {
        let Some(item) = page.item.clone() else {
            self.status = LoadStatus { text: "Programmet findes ikke længere.".into(), failed: false };
            return;
        };
        self.status = LoadStatus::default();
        self.season = is_season(&item);
        let title = if self.season && !page.show_title.is_empty() { page.show_title.clone() } else { item.title.clone() };
        self.title_lines = ctx.gfx.wrap(F_DETAIL_TITLE, &title, INFO_W, TITLE_LINES);
        self.meta = meta_line(&page, &item, self.season);
        self.text_lines = ctx.gfx.wrap(F_HERO_TEXT, &item.description, INFO_W, TEXT_LINES);
        let first = if self.season { page.episodes.first().cloned() } else { Some(item.clone()) };
        self.buttons = ButtonRow::new();
        if let Some(first) = &first {
            self.buttons.add(&play_label(self.season, first));
        }
        self.list_button = (plan_list_key(&item, true) != ListPlan::Ignore).then(|| {
            self.buttons.add(LIST_LABEL);
            usize::from(first.is_some())
        });
        self.play_target = first;
        if page.seasons.len() > 1 {
            let widths: Vec<i32> = page.seasons.iter().map(|s| ctx.gfx.measure(F_SEASON, &format!("Sæson {}", s.number))).collect();
            self.season_tabs = season_tabs(&widths);
            self.pick.index = page.seasons.iter().position(|s| s.id == page.season_id).unwrap_or(0);
            self.seasons = page.seasons.clone();
        }
        if !page.episodes.is_empty() {
            self.set_episodes(ctx, page.episodes.clone(), &item.id);
        }
        self.rows = page.rows.iter().cloned().map(RowView::new).collect();
        self.item = Some(item);
        self.mark();
        self.prepare.touch(self.now_ms(ctx));
        ctx.animate(Duration::from_millis(300));
    }

    /// at: the episode the row starts at ('' = the first)
    fn set_episodes(&mut self, ctx: &mut Ctx, mut episodes: Vec<Item>, at: &str) {
        for e in &mut episodes {
            e.progress = progress_of(e);
        }
        let start = episode_start(&episodes, at);
        let mut row = RowView::new(Row { id: "episodes".into(), title: "Afsnit".into(), kind: RowKind::Landscape, items: episodes, ..Default::default() });
        row.set_focus(ctx, start);
        row.set_active(self.has_focus && self.zone == Zone::Episodes);
        self.episodes = Some(row);
    }

    fn shown_rows(&self) -> Vec<usize> {
        self.rows.iter().enumerate().filter(|(_, r)| r.loaded && !r.items.is_empty()).map(|(i, _)| i).collect()
    }

    fn zone_list(&self) -> Vec<Zone> {
        zones(!self.seasons.is_empty(), self.episodes.is_some(), &self.shown_rows())
    }

    /// The rows shown, top to bottom, with their heights
    fn row_pitches(&self) -> Vec<(Zone, i32)> {
        let mut out = Vec::new();
        if let Some(e) = &self.episodes {
            out.push((Zone::Episodes, row_pitch(e.data.kind)));
        }
        for i in self.shown_rows() {
            out.push((Zone::Row(i), row_pitch(self.rows[i].data.kind)));
        }
        out
    }

    /// Marks the active zone and scrolls the rows above the focused one away, so it stays in view
    fn mark(&mut self) {
        let (zone, has) = (self.zone, self.has_focus);
        self.buttons.set_active(has && zone == Zone::Buttons);
        if let Some(e) = &mut self.episodes {
            e.set_active(has && zone == Zone::Episodes);
        }
        for (i, r) in self.rows.iter_mut().enumerate() {
            r.set_active(has && zone == Zone::Row(i));
        }
        let pitches = self.row_pitches();
        let at = pitches.iter().position(|(z, _)| *z == zone);
        let heights: Vec<i32> = pitches.iter().map(|(_, h)| *h).collect();
        self.offset.set(lift(&heights, at) as f32, SCROLL);
    }

    fn move_to(&mut self, ctx: &mut Ctx, delta: i32) -> bool {
        match move_zone(&self.zone_list(), self.zone, delta) {
            Some(z) => {
                self.zone = z;
                self.mark();
                ctx.animate(SCROLL + Duration::from_millis(50));
                true
            }
            // Down at the bottom is used (nothing more); Up at the top goes to the shell
            None => delta > 0,
        }
    }

    fn play(&self, ctx: &mut Ctx, item: Item) {
        let playlist = self.episodes.as_ref().map(|e| e.items.clone()).unwrap_or_default();
        ctx.act(Action::Play(Box::new(VodPlayerView::new(item, playlist))));
    }

    fn select_season(&mut self, ctx: &mut Ctx, index: i32) {
        let kept = usize::try_from(index).ok().and_then(|i| self.seasons.get(i)).is_some_and(|s| catalog::page_kept(&s.path));
        let now = self.now_ms(ctx);
        if self.pick.select(index, self.seasons.len(), now, kept) {
            ctx.animate(Duration::from_millis(100));
        }
    }

    /// What the focus rests on in one of the page's rows: its page is fetched ahead (detail.ts `prefetchSoon`; not for
    /// the buttons and the episodes, which play)
    fn prefetch_target(&self) -> Option<Item> {
        match self.zone {
            Zone::Row(i) => self.rows.get(i).and_then(|r| r.focused().cloned()),
            _ => None,
        }
    }

    /// What the focus rests on gets ready: the playback info for Afspil or an episode
    fn prepare_now(&mut self, ctx: &mut Ctx) {
        let target = match self.zone {
            Zone::Buttons => self.play_target.clone(),
            Zone::Episodes => self.episodes.as_ref().and_then(|e| e.focused().cloned()),
            _ => None,
        };
        if let Some(item) = target {
            if !self.prepare_job.waiting() && !item.id.is_empty() {
                self.prepare_job = ctx.jobs.run(move |net| {
                    // The playback info (cached 2 min) and, for an HLS title, its playlists and key: the connection to
                    // DR's CDN is open and the DRM check done when Afspil is pressed (vod-player.ts `prepareStart`)
                    if let Ok(pb) = playstate::playback_cache().get(net, &LoginSession, &item.id) {
                        let wishes = playstate::wishes();
                        if let Ok(choice) = crate::api::playback::choose(&pb, &wishes) {
                            if let Some(s) = choice.streams.first().filter(|s| s.kind == crate::api::playback::StreamKind::Hls) {
                                let _ = crate::api::playback::check_hls(net, &s.url, wishes.quality.max_height());
                            }
                        }
                    }
                    Ok(())
                });
            }
        }
    }
}

/// How far the resume store says an item is watched (0 = not at all)
fn progress_of(item: &Item) -> f32 {
    let w = playstate::resume().get(&item.id);
    vod::progress(w.as_ref(), item.duration as f64).unwrap_or(0.0) as f32
}

impl View for DetailView {
    fn show(&mut self, ctx: &mut Ctx) {
        if !self.started {
            self.started = true;
            self.load(ctx);
        }
        // Back from the player: the episodes' bars show where each stopped
        if let Some(e) = &mut self.episodes {
            for it in &mut e.items {
                it.progress = progress_of(it);
            }
        }
    }

    fn hide(&mut self, _ctx: &mut Ctx) {
        self.prepare.cancel();
    }

    fn update(&mut self, ctx: &mut Ctx) {
        self.actions.update(ctx);
        match self.pending.poll() {
            Some(Ok(page)) => {
                crate::log(&format!("detail {}: {} episodes, {} rows", self.path, page.episodes.len(), page.rows.len()));
                self.render(ctx, page);
            }
            Some(Err(e)) => {
                crate::log(&format!("detail {}: {e}", self.path));
                self.status = LoadStatus { text: "Kunne ikke hente programmet.".into(), failed: true };
                ctx.animate(Duration::from_millis(100));
            }
            None => {}
        }
        let now = self.now_ms(ctx);
        if let Some(i) = self.pick.poll(now) {
            if let Some(s) = self.seasons.get(i) {
                let (path, k) = (s.path.clone(), i);
                self.season_pending = ctx.jobs.run(move |net| catalog::get_page(net, &path).map(|p| (k, p)));
            }
        }
        if let Some(Ok((k, page))) = self.season_pending.poll() {
            // Only the season the tabs still rest on
            if k == self.pick.index {
                self.set_episodes(ctx, page.episodes, "");
                self.mark();
                ctx.animate(Duration::from_millis(300));
            }
        }
        if self.prepare.poll(now) {
            self.prepare_now(ctx);
        }
        let _ = self.prepare_job.poll();
        self.prefetch_seasons.retain_mut(|p| p.poll().is_none() && p.waiting());
        let mut changed = false;
        for r in &mut self.rows {
            r.load(ctx);
            changed |= r.update(ctx);
        }
        if changed {
            // A row that turned out to have items shows; the zone it replaced stays valid
            if !self.zone_list().contains(&self.zone) {
                self.zone = Zone::Buttons;
            }
            self.mark();
            ctx.animate(Duration::from_millis(300));
        }
        if let Some(e) = &mut self.episodes {
            e.update(ctx);
        }
        // The season tabs' neighbours fetched ahead once the focus rests on them
        if self.zone == Zone::Seasons && self.pick.due.is_none() && self.prefetch_seasons.is_empty() {
            for i in [self.pick.index.wrapping_sub(1), self.pick.index + 1] {
                if let Some(s) = self.seasons.get(i) {
                    let path = s.path.clone();
                    if !catalog::page_kept(&path) {
                        self.prefetch_seasons.push(ctx.jobs.run(move |net| catalog::get_page(net, &path).map(|_| ())));
                    }
                }
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx) {
        if self.offset.moving() {
            ctx.animate(Duration::from_millis(30));
        }
        if let Some(item) = &self.item {
            let url = banner_image(item);
            if let Some((tex, fade)) = ctx.images.get(&url) {
                ctx.gfx.image(tex, rect(0, 0, W, BACKDROP_H), fade);
            }
        }
        // The shade: dark on the left for the text, dark below for the rows
        let b = rgba(0, 0, 0, 255);
        ctx.gfx.gradient_h(rect(0, 0, W * 55 / 100, H), b, 0.82, 0.35);
        ctx.gfx.gradient_h(rect(W * 55 / 100, 0, W * 25 / 100, H), b, 0.35, 0.0);
        ctx.gfx.gradient_v(rect(0, H * 35 / 100, W, H * 37 / 100), b, 0.0, 0.92);
        ctx.gfx.fill(rect(0, H * 72 / 100, W, H - H * 72 / 100), black(0.92));
        self.status.draw(ctx, 144);
        if self.item.is_none() {
            return;
        }
        let off = self.offset.value().round() as i32;
        let l = info_layout(self.title_lines.len(), self.text_lines.len(), !self.meta.is_empty());
        if l.buttons_y + BUTTON_H - off > 0 {
            for (k, line) in self.title_lines.iter().enumerate() {
                ctx.gfx.text_in(F_DETAIL_TITLE, line, INFO_X, l.title_y + k as i32 * TITLE_LINE - off, TITLE_LINE, white(1.0));
            }
            ctx.gfx.text_in(F_HERO_SUB, &self.meta, INFO_X, l.meta_y - off, META_H, white(0.6));
            for (k, line) in self.text_lines.iter().enumerate() {
                ctx.gfx.text_in(F_HERO_TEXT, line, INFO_X, l.text_y + k as i32 * TEXT_LINE - off, TEXT_LINE, white(0.82));
            }
            self.buttons.draw(ctx, INFO_X, l.buttons_y - off);
        }
        if !self.seasons.is_empty() {
            self.draw_seasons(ctx, SEASONS_Y - off);
        }
        let mut y = ROWS_Y - off;
        let order = self.row_pitches();
        for (zone, pitch) in order {
            let row = match zone {
                Zone::Episodes => self.episodes.as_mut(),
                Zone::Row(i) => self.rows.get_mut(i),
                _ => None,
            };
            if let Some(r) = row {
                if y + pitch > 0 && y < H {
                    r.draw(ctx, y);
                } else if y >= H && y < 2 * H {
                    r.prefetch(ctx);
                }
            }
            y += pitch;
        }
    }

    fn key(&mut self, ctx: &mut Ctx, key: Key) -> bool {
        let now = self.now_ms(ctx);
        // Restarted before the key is handled (a key that opens another screen clears it in hide()); OK starts or opens
        if key == Key::Ok {
            self.prepare.cancel();
        } else {
            self.prepare.touch(now);
        }
        match key {
            Key::Up | Key::Down => {
                let moved = self.move_to(ctx, if key == Key::Up { -1 } else { 1 });
                if moved {
                    ctx.act(Action::Prefetch(self.prefetch_target()));
                }
                moved
            }
            Key::Left | Key::Right => {
                let d = if key == Key::Left { -1 } else { 1 };
                match self.zone {
                    Zone::Buttons => self.buttons.move_by(d),
                    Zone::Seasons => self.select_season(ctx, self.pick.index as i32 + d),
                    Zone::Episodes => {
                        if let Some(e) = &mut self.episodes {
                            e.move_by(ctx, d);
                        }
                    }
                    Zone::Row(i) => {
                        if let Some(r) = self.rows.get_mut(i) {
                            r.move_by(ctx, d);
                        }
                    }
                }
                ctx.animate(Duration::from_millis(100));
                ctx.act(Action::Prefetch(self.prefetch_target()));
                true
            }
            Key::Ok => {
                match self.zone {
                    Zone::Buttons => {
                        if self.list_button == Some(self.buttons.index()) {
                            if let Some(it) = self.item.clone() {
                                self.actions.list_key(ctx, &it);
                            }
                        } else if let Some(t) = self.play_target.clone() {
                            self.play(ctx, t);
                        }
                    }
                    // An episode plays; anything else opens its own page
                    Zone::Episodes => {
                        if let Some(it) = self.episodes.as_ref().and_then(|e| e.focused().cloned()) {
                            self.play(ctx, it);
                        }
                    }
                    Zone::Row(i) => {
                        if let Some(it) = self.rows.get(i).and_then(|r| r.focused().cloned()) {
                            ctx.act(Action::Open(it));
                        }
                    }
                    Zone::Seasons => {}
                }
                true
            }
            Key::List => self.list_target().is_some_and(|it| self.actions.list_key(ctx, &it)),
            // A tile: its panel (an episode plays, as OK does); the buttons: the programme's own (no Åbn: it is open)
            Key::Hold => match self.zone {
                Zone::Episodes => {
                    let it = self.episodes.as_ref().and_then(|e| e.focused().cloned());
                    hold_key(ctx, it.as_ref(), None, OpenWith::Play)
                }
                Zone::Row(i) => {
                    let it = self.rows.get(i).and_then(|r| r.focused().cloned());
                    hold_key(ctx, it.as_ref(), None, OpenWith::Open)
                }
                Zone::Buttons | Zone::Seasons => hold_key(ctx, self.item.as_ref(), None, OpenWith::Nothing),
            },
            _ => false,
        }
    }

    fn set_focused(&mut self, focused: bool) {
        if focused != self.has_focus {
            self.has_focus = focused;
            self.mark();
        }
    }

    fn path(&self) -> Option<&str> {
        Some(&self.path)
    }

    fn retry(&mut self, ctx: &mut Ctx) -> bool {
        if !self.status.failed {
            return false;
        }
        self.load(ctx);
        true
    }
}

impl DetailView {
    fn draw_seasons(&self, ctx: &mut Ctx, y: i32) {
        let scroll = tabs_scroll(&self.season_tabs, self.pick.index);
        for (i, (x, w)) in self.season_tabs.iter().enumerate() {
            let x = &(x - scroll);
            let label = format!("Sæson {}", self.seasons[i].number);
            let selected = i == self.pick.index;
            let focused = selected && self.has_focus && self.zone == Zone::Seasons;
            let r = crate::ui::gfx::scaled(rect(*x, y, *w, SEASON_H), if focused { 1.08 } else { 1.0 });
            let (bg, fg) = if focused {
                (white(1.0), black(1.0))
            } else if selected {
                (white(0.16), white(1.0))
            } else {
                (rgba(0, 0, 0, 0), white(0.6))
            };
            ctx.gfx.round_fill(r, SEASON_H / 2, bg);
            let tw = ctx.gfx.measure(F_SEASON, &label);
            ctx.gfx.text_in(F_SEASON, &label, r.x + (r.w - tw) / 2, r.y, r.h, fg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, n: u32) -> Item {
        Item { id: id.into(), kind: "episode".into(), episode_number: n, ..Default::default() }
    }

    #[test]
    fn zones_top_to_bottom_and_moves() {
        let z = zones(true, true, &[0, 2]);
        assert_eq!(z, [Zone::Buttons, Zone::Seasons, Zone::Episodes, Zone::Row(0), Zone::Row(2)]);
        assert_eq!(move_zone(&z, Zone::Buttons, 1), Some(Zone::Seasons));
        assert_eq!(move_zone(&z, Zone::Episodes, 1), Some(Zone::Row(0)));
        assert_eq!(move_zone(&z, Zone::Row(2), 1), None);
        assert_eq!(move_zone(&z, Zone::Buttons, -1), None);
        // No seasons (a film): the buttons, then its rows
        assert_eq!(zones(false, false, &[1]), [Zone::Buttons, Zone::Row(1)]);
        // A zone that vanished (a row that came up empty) counts from the top
        assert_eq!(move_zone(&[Zone::Buttons, Zone::Episodes], Zone::Row(0), 1), Some(Zone::Episodes));
    }

    #[test]
    fn info_stacks_under_the_title() {
        let l = info_layout(1, 3, true);
        assert_eq!(l, InfoLayout { title_y: 138, meta_y: 138 + 84 + 18, text_y: 240 + 34 + 21, buttons_y: 295 + 120 + 42 });
        // A two-line title and no text push the rest by their lines
        let l = info_layout(2, 0, true);
        assert_eq!((l.meta_y, l.text_y, l.buttons_y), (324, 379, 421));
        // The longest block (2 + 3 lines) ends above the season tabs
        let l = info_layout(2, 3, true);
        assert!(l.buttons_y + BUTTON_H <= SEASONS_Y, "{}", l.buttons_y + BUTTON_H);
    }

    #[test]
    fn season_tabs_run_left_to_right() {
        let t = season_tabs(&[100, 120, 100]);
        assert_eq!(t, [(84, 154), (84 + 154 + 12, 174), (84 + 154 + 12 + 174 + 12, 154)]);
        assert!(season_tabs(&[]).is_empty());
    }

    #[test]
    fn many_season_tabs_scroll_the_selected_one_into_view() {
        // 19 tabs of 161 px + 12 gap from x = 84
        let tabs = season_tabs(&[107; 19]);
        assert_eq!(tabs_scroll(&tabs, 0), 0);
        // The last one that fits (right edge <= 1836) needs no scroll
        let fits = tabs.iter().rposition(|(x, w)| x + w <= 1920 - 84).unwrap();
        assert_eq!(tabs_scroll(&tabs, fits), 0);
        let last = tabs.len() - 1;
        let (x, w) = tabs[last];
        assert_eq!(x + w - tabs_scroll(&tabs, last), 1920 - 84);
        assert_eq!(tabs_scroll(&tabs, fits + 1), tabs[fits + 1].0 + tabs[fits + 1].1 - 1836);
        assert_eq!(tabs_scroll(&[], 3), 0);
    }

    #[test]
    fn meta_lines_like_the_web_app() {
        let season = Item { kind: "season".into(), season_number: 2, year: 2024, ..Default::default() };
        let page = Page {
            seasons: vec![Season::default(), Season::default(), Season::default()],
            episodes: vec![ep("1", 1), ep("2", 2)],
            ..Default::default()
        };
        assert_eq!(meta_line(&page, &season, true), "Sæson 2  ·  3 sæsoner  ·  2 afsnit  ·  2024");
        // One season: no count of seasons; season 0 reads as 1
        let one = Page { episodes: vec![ep("1", 1)], ..Default::default() };
        assert_eq!(meta_line(&one, &Item { kind: "season".into(), ..Default::default() }, true), "Sæson 1  ·  1 afsnit");
        let film = Item { subtitle: "Dansk drama".into(), duration: 5340, year: 2019, ..Default::default() };
        assert_eq!(meta_line(&Page::default(), &film, false), "Dansk drama  ·  1 t 29 min  ·  2019");
        assert_eq!(meta_line(&Page::default(), &Item::default(), false), "");
    }

    #[test]
    fn play_button_label() {
        assert_eq!(play_label(false, &ep("1", 4)), "Afspil");
        assert_eq!(play_label(true, &ep("1", 4)), "Afspil afsnit 4");
        assert_eq!(play_label(true, &ep("1", 0)), "Afspil afsnit 1");
    }

    #[test]
    fn episode_row_starts_at_the_open_episode() {
        let eps = vec![ep("a", 1), ep("b", 2), ep("c", 3)];
        assert_eq!(episode_start(&eps, "c"), 2);
        assert_eq!(episode_start(&eps, "b"), 1);
        // A season page ('' as `at`), or an id not in the list: the first
        assert_eq!(episode_start(&eps, ""), 0);
        assert_eq!(episode_start(&eps, "zzz"), 0);
        assert_eq!(episode_start(&[], "a"), 0);
    }

    #[test]
    fn rows_above_the_focus_scroll_away() {
        let pitches = [375, 519, 375];
        assert_eq!(lift(&pitches, None), 0);
        assert_eq!(lift(&pitches, Some(0)), 0);
        assert_eq!(lift(&pitches, Some(1)), 375);
        assert_eq!(lift(&pitches, Some(2)), 375 + 519);
    }

    #[test]
    fn a_start_is_prepared_when_the_focus_rests() {
        let mut t = PrepareTimer::default();
        assert!(!t.poll(10_000));
        t.touch(1000);
        assert!(!t.poll(1499));
        // Another key: the wait starts over
        t.touch(1400);
        assert!(!t.poll(1899));
        assert!(t.poll(1900));
        // Once
        assert!(!t.poll(2000));
        // OK cancels
        t.touch(3000);
        t.cancel();
        assert!(!t.poll(9000));
    }

    #[test]
    fn running_over_season_tabs_fetches_only_the_last() {
        let mut p = SeasonPick::default();
        assert!(!p.select(0, 4, 0, false), "same tab");
        assert!(!p.select(-1, 4, 0, false) && !p.select(4, 4, 0, false));
        assert!(p.select(1, 4, 1000, false));
        assert_eq!(p.poll(1299), None);
        assert!(p.select(2, 4, 1200, false));
        assert!(p.select(3, 4, 1250, false));
        assert_eq!(p.poll(1500), None);
        assert_eq!(p.poll(1550), Some(3));
        assert_eq!(p.poll(1600), None);
        // A season already kept shows at once
        assert!(p.select(2, 4, 2000, true));
        assert_eq!(p.poll(2000), Some(2));
    }
}
