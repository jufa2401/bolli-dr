//! A horizontal row of tiles (src/dr/ui/row.ts): items fetched when the row first comes near the screen, focus
//! wrapping around like a carousel, the strip scrolled so the focused tile has the one before it in view (a tile
//! always starts at the margin; at the end the row stops once the last tile is in), tiles scrolled past the left
//! margin fade out. Images are asked for the tiles in view and fetched ahead for the next screenful.

use super::anim::Anim;
use super::gfx::white;
use super::theme::*;
use super::tile::{draw_tile, tile_width};
use super::view::Ctx;
use crate::api::catalog::{self, Item, Row, with_more};
use crate::jobs::Pending;
use std::time::{Duration, Instant};

const SCROLL: Duration = Duration::from_millis(250);
const LIFT: Duration = Duration::from_millis(200);
/// A failed row is fetched again after this long (on a key press on the page)
const RETRY: Duration = Duration::from_secs(30);

pub struct RowView {
    pub data: Row,
    pub items: Vec<Item>,
    pub loaded: bool,
    loading: Pending<(Row, Vec<Item>)>,
    pub failed_at: Option<Instant>,
    focus: usize,
    active: bool,
    /// Tiles' left edges and widths from the strip's start (measured once: pills are as wide as their text)
    lefts: Vec<i32>,
    widths: Vec<i32>,
    offset: Anim,
    lift: Anim,
}

impl RowView {
    pub fn new(data: Row) -> RowView {
        let mut row = RowView {
            items: Vec::new(),
            loaded: false,
            loading: Pending::none(),
            failed_at: None,
            focus: 0,
            active: false,
            lefts: Vec::new(),
            widths: Vec::new(),
            offset: Anim::new(0.0),
            lift: Anim::new(0.0),
            data,
        };
        if !row.data.items.is_empty() {
            let items = with_more(&row.data, row.data.items.clone());
            row.take(items);
        }
        row
    }

    fn take(&mut self, items: Vec<Item>) {
        self.items = items;
        self.lefts.clear();
        self.widths.clear();
        self.focus = 0;
        self.offset.jump(0.0);
        self.loaded = true;
    }

    /// Fetched and found empty (or failed): the page collapses it
    pub fn empty(&self) -> bool {
        (self.loaded && self.items.is_empty()) || (self.failed_at.is_some() && !self.loaded)
    }

    pub fn focused(&self) -> Option<&Item> {
        self.items.get(self.focus)
    }

    /// Start fetching the items (once; again after a failure once RETRY has passed)
    pub fn load(&mut self, ctx: &mut Ctx) {
        if self.loaded || self.loading.waiting() || self.failed_at.is_some_and(|t| t.elapsed() < RETRY) {
            return;
        }
        let row = self.data.clone();
        self.loading = ctx.jobs.run(move |net| catalog::get_row_items(net, row));
    }

    /// Poll the fetch; true when the row changed (loaded or failed)
    pub fn update(&mut self, ctx: &mut Ctx) -> bool {
        match self.loading.poll() {
            Some(Ok((row, items))) => {
                self.data = row;
                let items = with_more(&self.data, items);
                self.take(items);
                self.failed_at = None;
                ctx.animate(Duration::from_millis(300));
                true
            }
            Some(Err(e)) => {
                crate::log(&format!("row {} ({}): {e}", self.data.id, self.data.title));
                self.failed_at = Some(Instant::now());
                true
            }
            None => false,
        }
    }

    /// Focus tile `index` at once, the strip scrolled to it without animation (a season's row starts at its episode)
    pub fn set_focus(&mut self, ctx: &mut Ctx, index: usize) {
        if index < self.items.len() {
            self.focus = index;
            self.measure(ctx);
            self.offset.jump(self.scroll_for(index) as f32);
        }
    }

    pub fn set_active(&mut self, active: bool) {
        if active != self.active {
            self.active = active;
            self.lift.jump(0.0);
            if active {
                self.lift.set(1.0, LIFT);
            }
        }
    }

    /// Move focus by delta, wrapping around at the ends
    pub fn move_by(&mut self, ctx: &mut Ctx, delta: i32) -> bool {
        let n = self.items.len() as i32;
        if n < 2 {
            return false;
        }
        self.focus = (self.focus as i32 + delta).rem_euclid(n) as usize;
        self.measure(ctx);
        self.offset.set(self.scroll_for(self.focus) as f32, SCROLL);
        self.lift.jump(0.0);
        self.lift.set(1.0, LIFT);
        ctx.animate(SCROLL + Duration::from_millis(50));
        true
    }

    fn measure(&mut self, ctx: &mut Ctx) {
        if self.lefts.len() == self.items.len() {
            return;
        }
        self.lefts.clear();
        self.widths.clear();
        let mut x = 0;
        for i in 0..self.items.len() {
            let w = tile_width(ctx, &self.items[i], self.data.kind);
            self.lefts.push(x);
            self.widths.push(w);
            x += w + GAP;
        }
    }

    /// The strip's scroll that keeps tile `focus` in view with the one before it
    fn scroll_for(&self, focus: usize) -> i32 {
        scroll_for(&self.lefts, &self.widths, focus)
    }

    /// Ask for the images of the tiles in view (draw does that) and those a screen further on
    pub fn prefetch(&mut self, ctx: &mut Ctx) {
        if self.data.kind == crate::api::catalog::RowKind::Text {
            return;
        }
        self.measure(ctx);
        let off = self.offset.target() as i32;
        for (i, item) in self.items.iter().enumerate() {
            if self.lefts[i] + self.widths[i] >= off && self.lefts[i] < off + 2 * W {
                ctx.images.prefetch(&tile_image(item, self.data.kind));
            }
        }
    }

    /// Draw at y (the top of the row's heading); focused: the page's focus is on this row
    pub fn draw(&mut self, ctx: &mut Ctx, y: i32) {
        self.measure(ctx);
        let size = tile_size(self.data.kind);
        if !self.data.title.is_empty() {
            let c = if self.active { white(1.0) } else { white(0.75) };
            let title = self.data.title.clone();
            ctx.gfx.text_in(F_ROW, &title, PAD, y, 42, c);
        }
        if self.offset.moving() || self.lift.moving() {
            ctx.animate(Duration::from_millis(30));
        }
        let off = self.offset.value();
        let lift = self.lift.value();
        let top = y + size.head;
        let mut focused_at = None;
        for i in 0..self.items.len() {
            let left = self.lefts[i] as f32;
            let x = PAD as f32 + left - off;
            if x > W as f32 || x + (self.widths[i] as f32) < 0.0 {
                continue;
            }
            // Past the left margin: fades out over half a tile
            let alpha = if left >= off - 1.0 { 1.0 } else { (1.0 - (off - left) / (self.widths[i] as f32 * 0.5)).max(0.0) };
            if self.active && i == self.focus {
                focused_at = Some((x as i32, alpha));
                continue;
            }
            let item = self.items[i].clone();
            draw_tile(ctx, &item, self.data.kind, x as i32, top, 0.0, alpha);
        }
        // The focused tile last: it lifts over its neighbours
        if let Some((x, alpha)) = focused_at {
            let item = self.items[self.focus].clone();
            draw_tile(ctx, &item, self.data.kind, x, top, lift, alpha);
        }
        if !self.loaded && self.items.is_empty() {
            // Not fetched yet: placeholders where the tiles will be
            let mut x = PAD;
            while x < W {
                ctx.gfx.round_fill(super::gfx::rect(x, top, size.w, size.h), TILE_RADIUS, TILE_BG);
                x += size.w + GAP;
            }
        }
    }
}

/// The strip's scroll for focus: the tile before the focused one starts at the margin, but the strip stops once
/// its last tile is in (row.ts scroll())
pub fn scroll_for(lefts: &[i32], widths: &[i32], focus: usize) -> i32 {
    if lefts.is_empty() {
        return 0;
    }
    let room = W - 2 * PAD;
    let max = lefts[lefts.len() - 1] + widths[widths.len() - 1] - lefts[0] - room;
    let mut first = focus.saturating_sub(1);
    while first > 0 && lefts[first - 1] - lefts[0] >= max {
        first -= 1;
    }
    lefts[first] - lefts[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolls_like_the_web_row() {
        // 10 landscape tiles: 384 wide, 420 apart; the room is 1752 (four and a bit tiles)
        let lefts: Vec<i32> = (0..10).map(|i| i * 420).collect();
        let widths = vec![384; 10];
        assert_eq!(scroll_for(&lefts, &widths, 0), 0);
        assert_eq!(scroll_for(&lefts, &widths, 1), 0);
        assert_eq!(scroll_for(&lefts, &widths, 2), 420);
        assert_eq!(scroll_for(&lefts, &widths, 5), 1680);
        // The end: the last tile's right edge (4164) minus the room (1752) = 2412; stops at the first tile left
        // of the one that reaches it
        assert_eq!(scroll_for(&lefts, &widths, 9), 2520);
        // A short row never scrolls
        assert_eq!(scroll_for(&lefts[..3], &widths[..3], 2), 0);
    }
}
