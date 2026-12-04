//! The screens (the TV app's `views/`, ported to GPUI): what a screen is, what it may ask of the app, and the
//! state they share (the live channels, the video).

pub mod account;
pub mod detail;
pub mod grid;
pub mod guide;
pub mod live;
pub mod page;
pub mod player;
pub mod search;
pub mod settings;

use bolli_core::api::catalog::{self, Item, Row, RowKind, Source};
use bolli_core::api::schedules::{self, Channel, GuideCache, Schedules};
use bolli_core::jobs::{Jobs, Pending};
use bolli_core::live::state::LiveState;
use gpui_kit::AnyElement;

use crate::media::{NowPlaying, Remote};
use crate::nav::Key;
use crate::player::{PlayState, Player, VideoRect};
use crate::ui::Ui;

/// What a screen asks the app to do (the TV app's `Action`)
pub enum Action {
    /// Open an item the way the TV's `open_item` does: a list's grid, a channel, an event, a link page, a detail page
    Open(Item),
    Push(Box<dyn Screen>),
    Back,
    /// An on-demand title (logged out: the login first, as `playItem`). `playlist`: its season's episodes.
    PlayVod { item: Item, playlist: Vec<Item>, from: Option<f64> },
    /// A live channel full screen (index in the channel list)
    PlayLive(usize),
    Toast(String),
    /// Logged in or out: the catalogue sections are built again
    LoginChanged,
    /// Live-siden changed: the Live section is built again
    RebuildLive,
}

/// The one video player, under the window, with what it plays
#[derive(Default)]
pub struct Video {
    pub player: Option<Box<dyn Player>>,
    pub url: Option<String>,
}

impl Video {
    /// Plays `url` from `start` seconds (anew even when it is the same address)
    pub fn play(&mut self, url: &str, start: f64) -> Result<(), String> {
        let p = self.player.as_mut().ok_or("ingen videoafspiller")?;
        eprintln!("bolli-desktop: load {url} at {start:.0}s");
        p.load_at(url, start)?;
        self.url = Some(url.to_string());
        Ok(())
    }

    /// Plays `url` unless it plays already (a live preview that goes full screen)
    pub fn tune(&mut self, url: &str) -> Result<(), String> {
        if self.url.as_deref() == Some(url) {
            if let Some(p) = self.player.as_mut()
                && p.state() == PlayState::Paused
            {
                p.play();
            }
            return Ok(());
        }
        self.play(url, 0.0)
    }

    pub fn stop(&mut self) {
        if self.url.take().is_some()
            && let Some(p) = self.player.as_mut()
        {
            p.stop();
        }
    }

    pub fn state(&self) -> PlayState {
        match (&self.player, &self.url) {
            (Some(p), Some(_)) => p.state(),
            _ => PlayState::Loading,
        }
    }

    pub fn position(&self) -> Option<f64> {
        self.url.as_ref()?;
        self.player.as_ref()?.position()
    }

    pub fn duration(&self) -> Option<f64> {
        self.url.as_ref()?;
        self.player.as_ref()?.duration()
    }

    pub fn p(&mut self) -> Option<&mut Box<dyn Player>> {
        self.url.as_ref()?;
        self.player.as_mut()
    }
}

/// The live channels and their schedules, shared by Live, Guide, the live player and opening a channel item
pub struct Live {
    pub state: LiveState,
    pub loaded: bool,
    pub error: Option<String>,
    channels_job: Pending<Vec<Channel>>,
    schedules_job: Pending<Schedules>,
    pub guide_cache: GuideCache,
    asked_at: i64,
}

impl Default for Live {
    fn default() -> Live {
        Live {
            state: LiveState::default(),
            loaded: false,
            error: None,
            channels_job: Pending::none(),
            schedules_job: Pending::none(),
            guide_cache: GuideCache::new(),
            // Asked at once (the clock is epoch ms)
            asked_at: i64::MIN / 2,
        }
    }
}

impl Live {
    /// Every tick: the channel list once (again after a failure, every 30 s), the schedules every 5 minutes or when a
    /// programme ended. True when something new arrived.
    pub fn tick(&mut self, jobs: &Jobs, now_ms: i64) -> bool {
        let mut changed = false;
        match self.channels_job.poll() {
            Some(Ok(channels)) => {
                eprintln!("bolli-desktop: {} live channels", channels.len());
                self.state.set_channels(channels);
                self.loaded = true;
                self.error = None;
                changed = true;
            }
            Some(Err(e)) => {
                eprintln!("bolli-desktop: channels: {e}");
                self.error = Some("Kunne ikke hente kanalerne.".into());
                changed = true;
            }
            None => {}
        }
        if !self.loaded && !self.channels_job.waiting() && now_ms - self.asked_at > 30_000 {
            self.asked_at = now_ms;
            self.channels_job = jobs.run(|net| schedules::channels(net));
        }
        match self.schedules_job.poll() {
            Some(Ok(s)) => {
                self.state.apply_schedules(s, now_ms);
                changed = true;
            }
            Some(Err(e)) => eprintln!("bolli-desktop: schedules: {e}"),
            None => {}
        }
        if self.loaded && !self.schedules_job.waiting() && self.state.needs_schedule_refresh(now_ms)
            && let Some(req) = self.state.begin_schedule_refresh(now_ms)
        {
            self.schedules_job = jobs.run(move |net| req.fetch(net));
        }
        changed
    }

    pub fn channel_index(&self, id: &str) -> Option<usize> {
        self.state.channel_index(id)
    }
}

/// What the screens get when they act
pub struct Env<'a> {
    pub jobs: &'a Jobs,
    pub video: &'a mut Video,
    pub live: &'a mut Live,
    pub actions: Vec<Action>,
    /// Epoch ms
    pub now_ms: i64,
    /// The app's monotonic clock, ms
    pub mono_ms: u64,
}

impl Env<'_> {
    pub fn act(&mut self, a: Action) {
        self.actions.push(a);
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.actions.push(Action::Toast(text.into()));
    }
}

/// A screen: a section's own (Forside, Live …) or one pushed on top (a detail page, a grid, a player)
pub trait Screen {
    /// The page path it shows (opening it again while it is in front does nothing)
    fn path(&self) -> Option<&str> {
        None
    }
    fn show(&mut self, _env: &mut Env) {}
    fn hide(&mut self, _env: &mut Env) {}
    /// Polls its jobs and timers; true when it should be drawn again
    fn update(&mut self, env: &mut Env) -> bool;
    /// An arrow, Enter, Back … key; false: not used (Up at the top then goes to the menu, Back goes back)
    fn key(&mut self, key: Key, env: &mut Env) -> bool;
    /// Typed text (Søg); false: not used
    fn typed(&mut self, _text: &str, _env: &mut Env) -> bool {
        false
    }
    /// A click on the thing at (row, col) of its focus model
    fn click(&mut self, row: usize, col: usize, double: bool, env: &mut Env);
    /// The mouse is over (row, col): it takes the focus; true when that changed something
    fn hover(&mut self, _row: usize, _col: usize, _env: &mut Env) -> bool {
        false
    }
    /// A click on a seek bar at `share` (0..1) of its length
    fn seek_share(&mut self, _share: f32, _env: &mut Env) {}
    /// A full-screen player: whether its bar / info is on screen now (`mono_ms`); when it is not, the pointer hides
    fn controls_shown(&self, _mono_ms: u64) -> bool {
        true
    }
    /// The mouse moved anywhere (a player shows its bar)
    fn mouse_moved(&mut self, _env: &mut Env) -> bool {
        false
    }
    fn render(&mut self, ui: &mut Ui) -> AnyElement;
    /// Where the video shows (None: no video on this screen; the app stops it)
    fn video_rect(&self, _vw: f32, _vh: f32) -> Option<VideoRect> {
        None
    }
    /// True for a full-screen player: no menu, no background
    fn full_screen(&self) -> bool {
        false
    }
    /// How soon `update` wants calling again (ms)
    fn tick_ms(&self) -> u64 {
        1000
    }
    /// Whether it puts the menu's focus into it on Down (false: nothing to focus)
    fn can_focus(&self) -> bool {
        true
    }
    /// The app's login changed or a title was watched: rows of the user's lists fetch again
    fn refresh_personal(&mut self) {}
    /// A command from the system's media controls (media keys, AirPods, Control Center); false: not used
    fn remote(&mut self, _cmd: Remote, _env: &mut Env) -> bool {
        false
    }
    /// What plays, for the system's Now Playing (None: nothing; it is cleared)
    fn now_playing(&self, _live: &Live, _now_ms: i64) -> Option<NowPlaying> {
        None
    }
}

/// A row of a page: its items load on a worker when it comes near
pub struct RowState {
    pub row: Row,
    pub items: Vec<Item>,
    pub loaded: bool,
    pub failed: bool,
    job: Pending<(Row, Vec<Item>)>,
}

impl RowState {
    pub fn new(row: Row) -> RowState {
        // A row that came with its items (and no further page to ask) shows at once
        let ready = !row.items.is_empty() && catalog::row_items_url(&row).is_none() && row.source == Source::List;
        let items = if ready { catalog::with_more(&row, row.items.clone()) } else { Vec::new() };
        RowState { row, items, loaded: ready, failed: false, job: Pending::none() }
    }

    pub fn load(&mut self, jobs: &Jobs) {
        if self.loaded || self.failed || self.job.waiting() {
            return;
        }
        let row = self.row.clone();
        self.job = jobs.run(move |net| catalog::get_row_items(net, row));
    }

    /// Fetch again (the user's lists after watching or logging in)
    pub fn refresh(&mut self) {
        if matches!(self.row.source, Source::User | Source::Recommendation) {
            self.loaded = false;
            self.failed = false;
        }
    }

    /// True when the items arrived (or failed)
    pub fn update(&mut self) -> bool {
        match self.job.poll() {
            Some(Ok((row, items))) => {
                let items = if row.source == Source::List { catalog::with_more(&row, items) } else { items };
                self.row = row;
                self.items = items;
                self.loaded = true;
                true
            }
            Some(Err(e)) => {
                eprintln!("bolli-desktop: row {}: {e}", self.row.title);
                self.failed = true;
                true
            }
            None => false,
        }
    }

    pub fn kind(&self) -> RowKind {
        self.row.kind
    }
}

/// The resume store's share watched (0 = none), for the episodes' and tiles' bars
pub fn progress_of(item: &Item) -> f32 {
    let w = bolli_core::playstate::resume().get(&item.id);
    bolli_core::vod::progress(w.as_ref(), item.duration as f64).unwrap_or(0.0) as f32
}
