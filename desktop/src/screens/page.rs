//! A page of rows (src/dr/views/page.ts): Forside, Kategorier, Børn, a link's page, a letter's A-Å page, Mit
//! indhold. The rows that come without items load when the focus comes near; DR's lists end with "Se alle".

use bolli_core::api::catalog::{self, Page, RowKind};
use bolli_core::jobs::Pending;
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::{Action, Env, RowState, Screen};
use crate::nav::{GridFocus, Key, Move};
use crate::theme;
use crate::ui::{self, Scrolls, Ui};

/// Rows below the focus that load ahead
const LOAD_AHEAD: usize = 6;

pub struct PageScreen {
    path: String,
    job: Pending<Page>,
    status: Option<String>,
    rows: Vec<RowState>,
    focus: GridFocus,
    scrolls: Scrolls,
    page_scroll: ScrollHandle,
    started: bool,
}

impl PageScreen {
    pub fn new(path: &str) -> PageScreen {
        PageScreen {
            path: path.to_string(),
            job: Pending::none(),
            status: Some("Henter …".into()),
            rows: Vec::new(),
            focus: GridFocus::default(),
            scrolls: Scrolls::default(),
            page_scroll: ScrollHandle::new(),
            started: false,
        }
    }

    fn lengths(&self) -> Vec<usize> {
        self.rows.iter().map(|r| if r.loaded { r.items.len() } else { 0 }).collect()
    }

    fn load(&mut self, env: &mut Env) {
        let path = self.path.clone();
        self.status = Some("Henter …".into());
        self.job = env.jobs.run(move |net| catalog::get_page(net, &path));
    }

    fn scroll_to_focus(&mut self) {
        let (r, c) = self.focus.get();
        self.page_scroll.scroll_to_item(r);
        self.scrolls.get(r).scroll_to_item(c);
    }

    fn open_focused(&mut self, env: &mut Env) {
        let (r, c) = self.focus.get();
        if let Some(item) = self.rows.get(r).and_then(|row| row.items.get(c)) {
            env.act(Action::Open(item.clone()));
        }
    }
}

impl Screen for PageScreen {
    fn path(&self) -> Option<&str> {
        Some(&self.path)
    }

    fn show(&mut self, env: &mut Env) {
        if !self.started {
            self.started = true;
            self.load(env);
        }
    }

    fn update(&mut self, env: &mut Env) -> bool {
        let mut changed = false;
        match self.job.poll() {
            Some(Ok(page)) => {
                eprintln!("bolli-desktop: page {}: {} rows", self.path, page.rows.len());
                self.rows = page.rows.into_iter().map(RowState::new).collect();
                self.status = self.rows.is_empty().then(|| "Her er ikke noget lige nu.".to_string());
                changed = true;
            }
            Some(Err(e)) => {
                eprintln!("bolli-desktop: page {}: {e}", self.path);
                self.status = Some("Kunne ikke hente siden. Tryk Enter for at prøve igen.".into());
                changed = true;
            }
            None => {}
        }
        let near = self.focus.row + LOAD_AHEAD;
        for (i, r) in self.rows.iter_mut().enumerate() {
            if i <= near {
                r.load(env.jobs);
            }
            changed |= r.update();
        }
        if changed {
            let lengths = self.lengths();
            self.focus.clamp(&lengths);
        }
        changed
    }

    fn key(&mut self, key: Key, env: &mut Env) -> bool {
        if self.rows.is_empty() {
            if key == Key::Enter && !self.job.waiting() {
                self.load(env);
                return true;
            }
            return false;
        }
        match key {
            Key::Enter => {
                self.open_focused(env);
                true
            }
            Key::Left | Key::Right | Key::Up | Key::Down => match self.focus.key(key, &self.lengths()) {
                Move::Moved => {
                    self.scroll_to_focus();
                    true
                }
                Move::Edge => true,
                Move::AtTop => false,
            },
            _ => false,
        }
    }

    fn click(&mut self, row: usize, col: usize, _double: bool, env: &mut Env) {
        self.focus.set(row, col);
        self.open_focused(env);
    }

    fn hover(&mut self, row: usize, col: usize, _env: &mut Env) -> bool {
        if self.focus.get() == (row, col) {
            return false;
        }
        self.focus.set(row, col);
        true
    }

    fn can_focus(&self) -> bool {
        self.lengths().iter().any(|n| *n > 0)
    }

    fn refresh_personal(&mut self) {
        for r in &mut self.rows {
            r.refresh();
        }
    }

    fn render(&mut self, ui: &mut Ui) -> AnyElement {
        let mut page = div().id("page").size_full().overflow_y_scroll().track_scroll(&self.page_scroll).flex().flex_col().gap(px(28.0)).pt(px(8.0)).pb(px(48.0));
        if let Some(s) = &self.status {
            page = page.child(ui::note(s.clone()));
        }
        let (fr, fc) = self.focus.get();
        for i in 0..self.rows.len() {
            let scroll = self.scrolls.get(i);
            let r = &self.rows[i];
            if !r.loaded || r.items.is_empty() {
                // Keeps the children's indexes equal to the rows' (scrolling to a row)
                page = page.child(div());
                continue;
            }
            // The hero row's name is DR's internal one ("DRTV Hero Monday 06.00"): no heading, as in the web app
            let title = if r.kind() == RowKind::Hero { "" } else { r.row.title.as_str() };
            page = page.child(ui::strip(ui, title, &r.items, r.kind(), i, (fr == i).then_some(fc), &scroll, "pg"));
        }
        div().size_full().bg(theme::bg()).child(page).into_any_element()
    }
}
