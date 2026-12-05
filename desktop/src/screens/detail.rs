//! Detail page for a programme, film, episode or season (src/dr/views/detail.ts, the TV's views/detail.rs). A season
//! shows its series title, season tabs and its episodes as a row; an episode shows its own title and its season the
//! same way, the row starting at it. The page's own rows follow below. Afspil plays the title (a season: its first
//! episode); an episode tile plays that episode with its season as the playlist (next episode).
//!
//! Where the user is (core `series.rs`, design in native/docs/series-nav.md): a series page opens on the season last
//! watched (and moves on after a finished one), Afspil continues there ("Fortsæt afsnit 5  ·  12 min tilbage"), the
//! episodes row starts at that episode with a badge, finished episodes carry a check and the meta line counts them.

use justin_dr_core::api::account;
use justin_dr_core::api::catalog::{self, Item, Page, RowKind, Season, format_duration};
use justin_dr_core::jobs::Pending;
use justin_dr_core::panel::OpenWith;
use justin_dr_core::series::{self, UpNext};
use justin_dr_core::{playstate, session};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, RowState, Screen, tile_panel};
use crate::nav::{GridFocus, Key, Move};
use crate::theme;
use crate::ui::{self, Scrolls, Ui};

/// A season is fetched once the focus rests on its tab
const SEASON_MS: u64 = 300;
const LIST_LABEL: &str = "Tilføj til Min liste";
/// What the focus rests on gets its playback info fetched ahead once it has rested this long
const PREPARE_MS: u64 = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Buttons,
    Seasons,
    Episodes,
    /// One of the page's own rows (index into `rows`)
    Row(usize),
}

fn zones(has_seasons: bool, has_episodes: bool, rows: usize) -> Vec<Zone> {
    let mut out = vec![Zone::Buttons];
    if has_seasons {
        out.push(Zone::Seasons);
    }
    if has_episodes {
        out.push(Zone::Episodes);
    }
    out.extend((0..rows).map(Zone::Row));
    out
}

/// The backdrop's size in the window (logical px): across the top right, 72 % of the width
fn backdrop_size(vw: f32) -> (f32, f32) {
    (vw * 0.72, vw * 0.72 * 9.0 / 16.0)
}

/// The page's backdrop picture as the page asks for it at this window width ("" for none); the prefetch asks for the same
/// address, so the picture is there when the page opens
pub fn backdrop_url(item: &Item, vw: f32) -> String {
    let src = if !item.images.wallpaper.is_empty() { &item.images.wallpaper } else { &item.images.tile };
    if src.is_empty() {
        return String::new();
    }
    let (bw, bh) = backdrop_size(vw);
    catalog::image_url(src, (bw * 2.0) as i32, (bh * 2.0) as i32, None)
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

pub struct DetailScreen {
    path: String,
    job: Pending<Page>,
    status: Option<String>,
    item: Option<Item>,
    season: bool,
    title: String,
    meta: String,
    buttons: Vec<String>,
    play_target: Option<Item>,
    list_button: Option<usize>,
    seasons: Vec<Season>,
    season_index: usize,
    season_due: Option<u64>,
    season_job: Pending<(usize, Page)>,
    episodes: Vec<Item>,
    rows: Vec<RowState>,
    focus: GridFocus,
    scrolls: Scrolls,
    page_scroll: ScrollHandle,
    list_job: Pending<String>,
    /// The title the focus rests on (Afspil or an episode) and when its playback info is fetched ahead; the id last done
    prepare: Option<(String, u64)>,
    prepared: String,
    prepare_job: Pending<()>,
    started: bool,
    /// Afspil at once when the page is here (the command line's --play-path)
    autoplay: bool,
    /// Where the user is in the season shown
    plan: Option<UpNext>,
    /// The page chose the season by itself (the one last watched, the next after a finished one); the user picking a
    /// tab ends that
    auto_season: bool,
}

impl DetailScreen {
    pub fn new(path: &str) -> DetailScreen {
        DetailScreen {
            path: path.to_string(),
            job: Pending::none(),
            status: Some("Henter …".into()),
            item: None,
            season: false,
            title: String::new(),
            meta: String::new(),
            buttons: Vec::new(),
            play_target: None,
            list_button: None,
            seasons: Vec::new(),
            season_index: 0,
            season_due: None,
            season_job: Pending::none(),
            episodes: Vec::new(),
            rows: Vec::new(),
            focus: GridFocus::default(),
            scrolls: Scrolls::default(),
            page_scroll: ScrollHandle::new(),
            list_job: Pending::none(),
            prepare: None,
            prepared: String::new(),
            prepare_job: Pending::none(),
            started: false,
            autoplay: false,
            plan: None,
            auto_season: true,
        }
    }

    /// Plays the page's title once it is here
    pub fn autoplay(mut self) -> DetailScreen {
        self.autoplay = true;
        self
    }

    fn zone_list(&self) -> Vec<Zone> {
        zones(self.seasons.len() > 1, !self.episodes.is_empty(), self.rows.len())
    }

    /// The focus model's rows: one per zone
    fn lengths(&self) -> Vec<usize> {
        self.zone_list()
            .iter()
            .map(|z| match z {
                Zone::Buttons => self.buttons.len(),
                Zone::Seasons => self.seasons.len(),
                Zone::Episodes => self.episodes.len(),
                Zone::Row(i) => self.rows.get(*i).filter(|r| r.loaded).map_or(0, |r| r.items.len()),
            })
            .collect()
    }

    fn zone_at(&self, row: usize) -> Option<Zone> {
        self.zone_list().get(row).copied()
    }

    fn render_page(&mut self, page: Page) {
        let Some(item) = page.item.clone() else {
            self.status = Some("Programmet findes ikke længere.".into());
            return;
        };
        self.status = None;
        self.season = is_season(&item);
        self.title = if self.season && !page.show_title.is_empty() { page.show_title.clone() } else { item.title.clone() };
        self.meta = meta_line(&page, &item, self.season);
        let first = if self.season { page.episodes.first().cloned() } else { Some(item.clone()) };
        self.buttons.clear();
        if let Some(first) = &first {
            self.buttons.push(play_label(self.season, first));
        }
        self.list_button = account::listable(&session::to_account(&item), false).then(|| {
            self.buttons.push(LIST_LABEL.into());
            self.buttons.len() - 1
        });
        self.play_target = first;
        if page.seasons.len() > 1 {
            self.season_index = page.seasons.iter().position(|s| s.id == page.season_id).unwrap_or(0);
            self.seasons = page.seasons.clone();
        }
        self.item = Some(item.clone());
        // (Before the episodes: their row remembers the column it starts at)
        self.focus = GridFocus::default();
        // An episode's page: the row starts at it; a season's: where the user is
        self.set_episodes(page.episodes.clone(), if self.season { "" } else { &item.id });
        self.rows = page.rows.into_iter().map(RowState::new).collect();
        if self.season {
            self.follow_memory();
        }
        let lengths = self.lengths();
        self.focus.clamp(&lengths);
    }

    /// The episodes' bars, checks and the badge where the user is; returns where that is
    fn mark_episodes(&self, items: &mut [Item]) -> Option<UpNext> {
        let show = self.item.as_ref().map(|i| i.show_id.as_str()).unwrap_or("");
        let last = series::memory().recall(show).map(|a| a.episode);
        let plan = series::up_next(items, series::watched, last.as_deref());
        series::mark(items, series::watched, plan.map(|p| (p.index(), p.badge())).filter(|(_, b)| !b.is_empty()));
        plan
    }

    /// Afspil and the meta line from where the user is
    fn update_play(&mut self) {
        let Some(item) = self.item.clone() else { return };
        let play_button = self.play_target.is_some() && self.list_button != Some(0);
        if self.season {
            if let Some(plan) = self.plan {
                self.play_target = self.episodes.get(plan.index()).cloned();
                if play_button && let Some(b) = self.buttons.first_mut() {
                    *b = series::play_label(&plan, &self.episodes);
                }
            }
            let number = self.seasons.get(self.season_index).map_or(item.season_number, |s| s.number);
            let c = series::count(&self.episodes, series::watched);
            self.meta = series::season_meta(number, self.seasons.len(), c, item.year);
        } else if play_button && let Some(b) = self.buttons.first_mut() {
            *b = series::title_label(series::watched(&item.id).as_ref(), item.duration);
        }
    }

    /// The season the user was last in, when the page shows another (opened, or back from the player after it went
    /// on into the next season); not once the user picked a tab
    fn follow_memory(&mut self) {
        if !self.auto_season || self.seasons.is_empty() {
            return;
        }
        let show = self.item.as_ref().map(|i| i.show_id.clone()).unwrap_or_default();
        let shown = self.seasons.get(self.season_index).map(|s| s.id.clone()).unwrap_or_default();
        if let Some(i) = series::opening_season(&self.seasons, &shown, series::memory().recall(&show).as_ref()) {
            self.pick_season(i, 0, true);
        }
    }

    fn set_episodes(&mut self, mut episodes: Vec<Item>, at: &str) {
        self.plan = self.mark_episodes(&mut episodes);
        let start = if at.is_empty() { self.plan.map_or(0, |p| p.index()) } else { episode_start(&episodes, at) };
        self.episodes = episodes;
        self.update_play();
        // A finished season, opened by itself: on to the next one (once)
        if self.season && self.auto_season && matches!(self.plan, Some(UpNext::Done(_))) && self.season_index + 1 < self.seasons.len() {
            self.auto_season = false;
            self.pick_season(self.season_index + 1, 0, true);
        }
        if let Some(row) = self.zone_list().iter().position(|z| *z == Zone::Episodes) {
            // The row starts at the open episode (keeping the focus where it is)
            let here = self.focus.get();
            self.focus.set(row, start);
            if here.0 != row {
                self.focus.set(here.0, here.1);
            }
            self.scrolls.get(row).scroll_to_item(start);
        }
    }

    fn activate(&mut self, env: &mut Env) {
        let (r, c) = self.focus.get();
        match self.zone_at(r) {
            Some(Zone::Buttons) => {
                if Some(c) == self.list_button {
                    self.add_to_list(env);
                } else if let Some(item) = self.play_target.clone() {
                    env.act(Action::PlayVod { item, playlist: self.episodes.clone(), from: None });
                }
            }
            Some(Zone::Seasons) => {
                self.auto_season = false;
                self.pick_season(c, env.mono_ms, true)
            }
            Some(Zone::Episodes) => {
                if let Some(item) = self.episodes.get(c).cloned() {
                    env.act(Action::PlayVod { item, playlist: self.episodes.clone(), from: None });
                }
            }
            Some(Zone::Row(i)) => {
                if let Some(row) = self.rows.get(i)
                    && let Some(item) = row.items.get(c)
                {
                    env.act(Action::OpenIn(item.clone(), row.row.list));
                }
            }
            None => {}
        }
    }

    /// The title the focus rests on, if it plays: Afspil's, or the focused episode
    fn playable_focus(&self) -> Option<&Item> {
        let (r, c) = self.focus.get();
        match self.zone_at(r)? {
            Zone::Buttons => self.play_target.as_ref(),
            Zone::Episodes => self.episodes.get(c),
            _ => None,
        }
    }

    /// The playback info of what the focus has rested on is fetched ahead (logged in only: DR asks for the login)
    fn prepare_ahead(&mut self, env: &mut Env) {
        let id = self.playable_focus().map(|i| i.id.clone()).filter(|id| !id.is_empty() && session::logged_in());
        let waiting_for = self.prepare.as_ref().map(|(i, _)| i.clone());
        self.prepare = match id {
            Some(id) if waiting_for.as_deref() == Some(id.as_str()) => self.prepare.take(),
            Some(id) if id == self.prepared => None,
            Some(id) => Some((id, env.mono_ms + PREPARE_MS)),
            None => None,
        };
        if let Some((id, due)) = self.prepare.clone()
            && env.mono_ms >= due
            && !self.prepare_job.waiting()
        {
            self.prepare = None;
            self.prepared = id.clone();
            self.prepare_job = env.jobs.run(move |net| {
                // Cached 2 minutes: Afspil then starts without asking DR again
                let _ = playstate::playback_cache().get(net, &justin_dr_core::session::LoginSession, &id);
                Ok(())
            });
        }
    }

    fn add_to_list(&mut self, env: &mut Env) {
        let Some(item) = self.item.clone() else { return };
        if !session::logged_in() {
            env.toast(justin_dr_core::api::auth::text::LOGIN_FOR_LIST);
            return;
        }
        if self.list_job.waiting() {
            return;
        }
        self.list_job = env.jobs.run(move |_| {
            let s = session::get().ok_or("ingen session")?;
            Ok(s.account.list_key(&session::to_account(&item), false).toast().unwrap_or_default())
        });
    }

    fn pick_season(&mut self, index: usize, now: u64, at_once: bool) {
        if index == self.season_index && !at_once {
            return;
        }
        self.season_index = index;
        let kept = self.seasons.get(index).is_some_and(|s| catalog::page_kept(&s.path));
        self.season_due = Some(now + if kept || at_once { 0 } else { SEASON_MS });
    }
}

impl Screen for DetailScreen {
    fn path(&self) -> Option<&str> {
        Some(&self.path)
    }

    fn show(&mut self, env: &mut Env) {
        if !self.started {
            self.started = true;
            let path = self.path.clone();
            self.job = env.jobs.run(move |net| catalog::get_page(net, &path));
        }
        // Back from the player: the bars, checks, badge and Afspil show where the user is now; the row moves to it
        // unless the focus is on it
        if !self.episodes.is_empty() {
            let mut items = std::mem::take(&mut self.episodes);
            self.plan = self.mark_episodes(&mut items);
            self.episodes = items;
            self.update_play();
            let zones = self.zone_list();
            if let (Some(plan), Some(er)) = (self.plan, zones.iter().position(|z| *z == Zone::Episodes))
                && self.focus.get().0 != er
            {
                let here = self.focus.get();
                self.focus.set(er, plan.index());
                self.focus.set(here.0, here.1);
                self.scrolls.get(er).scroll_to_item(plan.index());
            }
            if self.season {
                self.follow_memory();
            }
        }
    }

    fn update(&mut self, env: &mut Env) -> bool {
        let mut changed = false;
        match self.job.poll() {
            Some(Ok(page)) => {
                eprintln!("justin-dr: detail {}: {} episodes, {} rows", self.path, page.episodes.len(), page.rows.len());
                self.render_page(page);
                if std::mem::take(&mut self.autoplay)
                    && let Some(item) = self.play_target.clone()
                {
                    env.act(Action::PlayVod { item, playlist: self.episodes.clone(), from: None });
                }
                changed = true;
            }
            Some(Err(e)) => {
                eprintln!("justin-dr: detail {}: {e}", self.path);
                self.status = Some("Kunne ikke hente programmet.".into());
                changed = true;
            }
            None => {}
        }
        if let Some(due) = self.season_due
            && env.mono_ms >= due
        {
            self.season_due = None;
            if let Some(s) = self.seasons.get(self.season_index) {
                let (path, k) = (s.path.clone(), self.season_index);
                self.season_job = env.jobs.run(move |net| catalog::get_page(net, &path).map(|p| (k, p)));
            }
        }
        if let Some(Ok((k, page))) = self.season_job.poll()
            && k == self.season_index
        {
            self.set_episodes(page.episodes, "");
            changed = true;
        }
        if let Some(r) = self.list_job.poll() {
            let toast = r.unwrap_or_else(|_| "Kunne ikke tilføje den lige nu. Prøv igen.".into());
            if !toast.is_empty() {
                env.toast(toast);
            }
        }
        for r in &mut self.rows {
            r.load(env.jobs);
            changed |= r.update();
        }
        self.prepare_ahead(env);
        let _ = self.prepare_job.poll();
        if changed {
            let lengths = self.lengths();
            self.focus.clamp(&lengths);
        }
        changed
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        match key {
            Key::Enter => {
                self.activate(env);
                true
            }
            Key::Left | Key::Right | Key::Up | Key::Down => match self.focus.key(key, &self.lengths()) {
                Move::Moved => {
                    let (r, c) = self.focus.get();
                    self.page_scroll.scroll_to_item(r);
                    self.scrolls.get(r).scroll_to_item(c);
                    if self.zone_at(r) == Some(Zone::Seasons) && matches!(key, Key::Left | Key::Right) {
                        self.auto_season = false;
                        self.pick_season(c, env.mono_ms, false);
                    }
                    true
                }
                Move::Edge => true,
                // A pushed page: nothing above
                Move::AtTop => true,
            },
            _ => false,
        }
    }

    fn click(&mut self, row: usize, col: usize, _double: bool, env: &mut Env) {
        self.focus.set(row, col);
        self.activate(env);
    }

    fn hover(&mut self, row: usize, col: usize, _env: &mut Env) -> bool {
        if self.focus.get() == (row, col) {
            return false;
        }
        self.focus.set(row, col);
        true
    }

    /// The tile's panel (an episode plays, as OK does); the buttons and tabs: the programme's own (no Åbn: it is open)
    fn info(&mut self, at: Option<(usize, usize)>, env: &mut Env) -> bool {
        if let Some((r, c)) = at {
            self.focus.set(r, c);
        }
        let (r, c) = self.focus.get();
        let panel = match self.zone_at(r) {
            Some(Zone::Episodes) => self.episodes.get(c).and_then(|it| tile_panel(it, None, OpenWith::Play)),
            Some(Zone::Row(i)) => self.rows.get(i).and_then(|row| row.items.get(c).and_then(|it| tile_panel(it, row.row.list, OpenWith::Open))),
            Some(Zone::Buttons | Zone::Seasons) => self.item.as_ref().and_then(|it| tile_panel(it, None, OpenWith::Nothing)),
            None => None,
        };
        match panel {
            Some(a) => {
                env.act(a);
                true
            }
            None => false,
        }
    }

    /// What the focus rests on in one of the page's rows (not the buttons and the episodes, which play)
    fn prefetch_item(&self) -> Option<Item> {
        let (r, c) = self.focus.get();
        match self.zone_at(r)? {
            Zone::Row(i) => self.rows.get(i).and_then(|row| row.items.get(c)).cloned(),
            _ => None,
        }
    }

    fn tick_ms(&self) -> u64 {
        if self.season_due.is_some() || self.prepare.is_some() { 100 } else { 1000 }
    }

    fn refresh_personal(&mut self) {
        for r in &mut self.rows {
            r.refresh();
        }
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        let Some(item) = self.item.clone() else {
            return div().size_full().bg(theme::bg()).child(ui::note(self.status.clone().unwrap_or_default())).into_any_element();
        };
        let (fr, fc) = self.focus.get();
        let zones = self.zone_list();
        let row_of = |z: Zone| zones.iter().position(|x| *x == z);
        // The backdrop: the wallpaper across the top right, faded into the page
        let (bw, bh) = backdrop_size(ui.vw);
        let backdrop = ui.image(&backdrop_url(&item, ui.vw));
        let buttons_row = row_of(Zone::Buttons).unwrap_or(0);
        let buttons: Vec<AnyElement> = self
            .buttons
            .clone()
            .iter()
            .enumerate()
            .map(|(c, label)| ui::button(ui, format!("btn-{c}"), label, (fr, fc) == (buttons_row, c), buttons_row, c))
            .collect();
        let hero = div()
            .relative()
            .w_full()
            .min_h(px((bh * 0.82).max(380.0)))
            .when_some(backdrop, |d, src| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .w(px(bw))
                        .h(px(bh))
                        .child(img(src).size_full().object_fit(ObjectFit::Cover))
                        .child(div().absolute().inset_0().bg(linear_gradient(90.0, linear_color_stop(theme::black(1.0), 0.0), linear_color_stop(theme::black(0.0), 0.6))))
                        .child(div().absolute().inset_0().bg(linear_gradient(180.0, linear_color_stop(theme::black(0.0), 0.5), linear_color_stop(theme::black(1.0), 1.0)))),
                )
            })
            .child(
                div()
                    .relative()
                    .pl(theme::PAD)
                    .pt(px(70.0))
                    .w(px((ui.vw * 0.55).max(520.0)))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(div().text_size(px(46.0)).line_height(px(54.0)).font_weight(FontWeight::BOLD).line_clamp(2).child(self.title.clone()))
                    .when(!self.meta.is_empty(), |d| d.child(div().text_size(px(18.0)).text_color(theme::white(0.7)).child(self.meta.clone())))
                    .when(self.season && item.title != self.title, |d| d.child(div().text_size(px(20.0)).font_weight(FontWeight::SEMIBOLD).child(item.title.clone())))
                    .child(div().text_size(px(19.0)).line_height(px(27.0)).text_color(theme::white(0.85)).line_clamp(4).child(item.description.clone()))
                    .child(div().pt(px(14.0)).flex().gap(px(12.0)).children(buttons)),
            );
        let mut page = div().id("detail").size_full().overflow_y_scroll().restrict_scroll_to_axis().track_scroll(&self.page_scroll).flex().flex_col().gap(px(26.0)).pb(px(48.0)).child(hero);
        if let Some(sr) = row_of(Zone::Seasons) {
            let selected = self.season_index;
            let tabs: Vec<AnyElement> = self
                .seasons
                .clone()
                .iter()
                .enumerate()
                .map(|(c, s)| {
                    let focused = (fr, fc) == (sr, c) && ui.focused;
                    ui.hit(format!("season-{c}"), sr, c)
                        .flex_none()
                        .px(px(18.0))
                        .h(px(36.0))
                        .flex()
                        .items_center()
                        .rounded(px(18.0))
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(if focused { theme::white(1.0) } else if c == selected { theme::white(0.22) } else { theme::white(0.08) })
                        .text_color(if focused { theme::black(1.0) } else { theme::white(if c == selected { 1.0 } else { 0.7 }) })
                        .child(format!("Sæson {}", s.number))
                        .into_any_element()
                })
                .collect();
            let scroll = self.scrolls.get(sr);
            page = page.child(div().id("seasons").overflow_x_scroll().restrict_scroll_to_axis().track_scroll(&scroll).flex().gap(px(10.0)).px(theme::PAD).children(tabs));
        }
        if let Some(er) = row_of(Zone::Episodes) {
            let scroll = self.scrolls.get(er);
            page = page.child(ui::strip(ui, "Afsnit", &self.episodes, RowKind::Landscape, er, (fr == er).then_some(fc), &scroll, "ep"));
        }
        for i in 0..self.rows.len() {
            let zr = row_of(Zone::Row(i)).unwrap_or(0);
            let scroll = self.scrolls.get(zr);
            let r = &self.rows[i];
            if !r.loaded || r.items.is_empty() {
                page = page.child(div());
                continue;
            }
            page = page.child(ui::strip(ui, &r.row.title, &r.items, r.kind(), zr, (fr == zr).then_some(fc), &scroll, "dr"));
        }
        div().size_full().bg(theme::bg()).child(page).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's glob export has its own `test` attribute
    use super::{Zone, backdrop_url, episode_start, meta_line, play_label, zones};
    use justin_dr_core::api::catalog::{Item, Page, Season};

    #[test]
    fn zones_top_to_bottom() {
        assert_eq!(zones(true, true, 2), vec![Zone::Buttons, Zone::Seasons, Zone::Episodes, Zone::Row(0), Zone::Row(1)]);
        assert_eq!(zones(false, false, 0), vec![Zone::Buttons]);
    }

    #[test]
    fn the_backdrop_is_the_wallpaper_else_the_tile_at_the_pages_size() {
        use justin_dr_core::api::catalog::Images;
        let wall = "https://x/ResizeImage/w?Width=1";
        let item = Item { images: Images { tile: "https://x/ResizeImage/t?Width=1".into(), wallpaper: wall.into(), ..Default::default() }, ..Default::default() };
        let url = backdrop_url(&item, 1280.0);
        assert!(url.contains("/w?") && url.contains("Width=1843"), "{url}");
        let tile_only = Item { images: Images { tile: "https://x/ResizeImage/t?Width=1".into(), ..Default::default() }, ..Default::default() };
        assert!(backdrop_url(&tile_only, 1280.0).contains("/t?"));
        assert_eq!(backdrop_url(&Item::default(), 1280.0), "");
        // Another window width asks for another size
        assert_ne!(backdrop_url(&item, 1920.0), url);
    }

    #[test]
    fn labels_and_meta() {
        let ep = Item { episode_number: 3, ..Default::default() };
        assert_eq!(play_label(true, &ep), "Afspil afsnit 3");
        assert_eq!(play_label(false, &ep), "Afspil");
        let film = Item { subtitle: "Dansk drama".into(), duration: 5400, year: 2024, ..Default::default() };
        assert_eq!(meta_line(&Page::default(), &film, false), "Dansk drama  ·  1 t 30 min  ·  2024");
        let page = Page { seasons: vec![Season::default(), Season::default()], episodes: vec![Item::default(); 8], ..Default::default() };
        let season = Item { season_number: 2, ..Default::default() };
        assert_eq!(meta_line(&page, &season, true), "Sæson 2  ·  2 sæsoner  ·  8 afsnit");
        let eps = [Item { id: "a".into(), ..Default::default() }, Item { id: "b".into(), ..Default::default() }];
        assert_eq!(episode_start(&eps, "b"), 1);
        assert_eq!(episode_start(&eps, ""), 0);
    }
}
