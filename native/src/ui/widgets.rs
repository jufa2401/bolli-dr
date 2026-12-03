//! Small widgets shared by screens: a row of buttons (src/ui/buttons.ts), the progress bar with a marker (the
//! player's, osd.ts) and a check mark (the player menu's). Sizes are the web app's x 1.5 (see ui/theme.rs).

use super::gfx::{Gfx, black, rect, scaled, white};
use super::theme::*;
use super::view::Ctx;
use crate::sdl::{Color, Rect};

pub const BUTTON_H: i32 = 72;
pub const BUTTON_GAP: i32 = 21;
const BUTTON_PAD: i32 = 90;
const BUTTON_RADIUS: i32 = 18;

pub fn button_width(gfx: &mut Gfx, label: &str) -> i32 {
    gfx.measure(F_BUTTON, label) + BUTTON_PAD
}

/// One button with its top-left at x, y: dim; the focused one white, black text and a little bigger.
/// Returns its width.
pub fn draw_button(gfx: &mut Gfx, x: i32, y: i32, label: &str, focused: bool) -> i32 {
    let w = button_width(gfx, label);
    let r = scaled(rect(x, y, w, BUTTON_H), if focused { 1.08 } else { 1.0 });
    let (bg, fg) = if focused { (white(1.0), black(1.0)) } else { (white(0.16), white(1.0)) };
    gfx.round_fill(r, BUTTON_RADIUS, bg);
    let tw = gfx.measure(F_BUTTON, label);
    gfx.text_in(F_BUTTON, label, r.x + (r.w - tw) / 2, r.y, r.h, fg);
    w
}

/// A row of buttons that takes the focus as one unit: Left/Right move between them, OK presses the focused one;
/// the focus mark shows only while the row is active
#[derive(Debug, Default)]
pub struct ButtonRow {
    labels: Vec<String>,
    index: usize,
    active: bool,
}

impl ButtonRow {
    pub fn new() -> ButtonRow {
        ButtonRow::default()
    }

    pub fn add(&mut self, label: &str) {
        self.labels.push(label.to_string());
    }

    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// The focused button
    pub fn index(&self) -> usize {
        self.index
    }

    /// Left/Right: stops at the ends
    pub fn move_by(&mut self, delta: i32) {
        if !self.labels.is_empty() {
            self.index = (self.index as i32 + delta).clamp(0, self.labels.len() as i32 - 1) as usize;
        }
    }

    pub fn draw(&self, ctx: &mut Ctx, x: i32, y: i32) {
        let mut x = x;
        for (i, l) in self.labels.iter().enumerate() {
            x += draw_button(ctx.gfx, x, y, l, self.active && i == self.index) + BUTTON_GAP;
        }
    }
}

/// The filled width of a bar of width w at share 0..1
pub fn bar_fill(w: i32, share: f32) -> i32 {
    (w as f32 * share.clamp(0.0, 1.0)).round() as i32
}

/// A progress bar in r: the track, the filled part and, for a pending seek, a round marker at `marker` (0..1)
pub fn draw_bar(gfx: &mut Gfx, r: Rect, share: f32, marker: Option<f32>) {
    gfx.round_fill(r, r.h / 2, white(0.25));
    let w = bar_fill(r.w, share);
    if w > 0 {
        gfx.round_fill(rect(r.x, r.y, w.max(r.h), r.h), r.h / 2, white(1.0));
    }
    if let Some(m) = marker {
        let d = 22;
        let x = r.x + bar_fill(r.w, m) - d / 2;
        gfx.round_fill(rect(x, r.y + (r.h - d) / 2, d, d), d / 2, white(1.0));
    }
}

/// A check mark (two strokes, as the web app draws it with borders) in a 21 x 21 box at x, y
pub fn draw_check(gfx: &mut Gfx, x: i32, y: i32, c: Color) {
    let dot = |gfx: &mut Gfx, px: i32, py: i32| gfx.round_fill(rect(px - 2, py - 2, 5, 5), 2, c);
    // Short stroke down to the corner, long stroke up from it
    for k in 0..=7 {
        dot(gfx, x + 1 + k, y + 11 + k);
    }
    for k in 0..=13 {
        dot(gfx, x + 8 + k, y + 18 - k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_stop_at_the_ends() {
        let mut b = ButtonRow::new();
        b.move_by(1);
        b.add("Afspil");
        b.add("Start forfra");
        b.move_by(-1);
        assert_eq!(b.index, 0);
        b.move_by(1);
        b.move_by(1);
        assert_eq!(b.index, 1);
        b.move_by(-5);
        assert_eq!(b.index, 0);
    }

    #[test]
    fn bar_fill_is_the_share_of_the_width() {
        assert_eq!(bar_fill(1500, 0.0), 0);
        assert_eq!(bar_fill(1500, 0.5), 750);
        assert_eq!(bar_fill(1500, 1.0), 1500);
        // Out of range shares are held to the bar
        assert_eq!(bar_fill(1500, -0.2), 0);
        assert_eq!(bar_fill(1500, 1.7), 1500);
        assert_eq!(bar_fill(1500, 0.2073), 311);
    }
}
