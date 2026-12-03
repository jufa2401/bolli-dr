//! The top menu (src/ui/menu.ts): the app logo on the left, the sections side by side in the middle, the clock
//! (Danish time) on the right. Left/Right move along the sections (the shell switches section as the menu moves),
//! Down/OK go into the section. It slides away while the user is down in a section or on a pushed screen.

use super::anim::Anim;
use super::gfx::{faded, rect, rgba, scaled, white};
use super::theme::*;
use super::view::{Ctx, Key};
use std::time::Duration;

pub struct Section {
    pub id: &'static str,
    pub label: &'static str,
}

pub enum MenuKey {
    /// Moved to another section
    Select(&'static str),
    /// Down/OK: into the section
    Leave,
    Used,
    Unused,
}

pub struct Menu {
    sections: Vec<Section>,
    index: usize,
    focused: bool,
    /// 1 = shown, 0 = slid away
    shown: Anim,
    logo: String,
}

impl Menu {
    pub fn new(sections: Vec<Section>, logo: String) -> Menu {
        Menu { sections, index: 0, focused: true, shown: Anim::new(1.0), logo }
    }

    pub fn select(&mut self, id: &str) {
        if let Some(i) = self.sections.iter().position(|s| s.id == id) {
            self.index = i;
        }
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.shown.set(if hidden { 0.0 } else { 1.0 }, Duration::from_millis(250));
    }

    pub fn key(&mut self, key: Key) -> MenuKey {
        match key {
            Key::Left | Key::Right => {
                let next = self.index as i32 + if key == Key::Left { -1 } else { 1 };
                if next >= 0 && (next as usize) < self.sections.len() {
                    self.index = next as usize;
                    return MenuKey::Select(self.sections[self.index].id);
                }
                MenuKey::Used
            }
            Key::Down | Key::Ok => MenuKey::Leave,
            _ => MenuKey::Unused,
        }
    }

    pub fn draw(&mut self, ctx: &mut Ctx, unix_ms: i64) {
        if self.shown.moving() {
            ctx.animate(Duration::from_millis(30));
        }
        let a = self.shown.value();
        if a <= 0.01 {
            return;
        }
        // Slides up by 108 px (72 layout px) as it fades
        let dy = ((1.0 - a) * -108.0) as i32;
        if let Some((tex, fade)) = ctx.images.get(&self.logo) {
            let r = rect(PAD, 18 + dy, 60, 60);
            ctx.gfx.image(tex, r, fade * a);
        }
        // The tabs, centred
        let widths: Vec<i32> = self.sections.iter().map(|s| ctx.gfx.measure(F_MENU, s.label) + 60).collect();
        let total: i32 = widths.iter().sum::<i32>() + 9 * (widths.len() as i32 - 1);
        let mut x = (W - total) / 2;
        for (i, s) in self.sections.iter().enumerate() {
            let pill = rect(x, 21 + dy, widths[i], 54);
            let (bg, fg, scale) = if i == self.index && self.focused {
                (white(1.0), rgba(0, 0, 0, 255), 1.08)
            } else if i == self.index {
                (white(0.16), white(1.0), 1.0)
            } else {
                (white(0.0), white(0.6), 1.0)
            };
            let p = scaled(pill, scale);
            ctx.gfx.round_fill(p, p.h / 2, faded(bg, a));
            ctx.gfx.text_in(F_MENU, s.label, p.x + 30, p.y, p.h, faded(fg, a));
            x += widths[i] + 9;
        }
        let clock = danish_clock(unix_ms);
        let cw = ctx.gfx.measure(F_CLOCK, &clock);
        ctx.gfx.text(F_CLOCK, &clock, W - PAD - cw, 31 + dy, white(0.6 * a));
    }
}

/// Danish wall-clock "hh:mm" for an instant (the TV's own zone may differ): CET, CEST from 01:00 UTC on the last
/// Sunday of March to 01:00 UTC on the last Sunday of October
pub fn danish_clock(unix_ms: i64) -> String {
    let t = unix_ms + danish_offset_min(unix_ms) * 60_000;
    let mins = t.div_euclid(60_000).rem_euclid(24 * 60);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

pub fn danish_offset_min(unix_ms: i64) -> i64 {
    let year = 1970 + (unix_ms.div_euclid(86_400_000) as f64 / 365.2425) as i64;
    // (the estimate may be off by one at a year's edge; DST never starts or ends there)
    if unix_ms >= last_sunday_1utc(year, 3) && unix_ms < last_sunday_1utc(year, 10) { 120 } else { 60 }
}

/// 01:00 UTC on the last Sunday of month (1-12) as ms since the epoch
fn last_sunday_1utc(year: i64, month: i64) -> i64 {
    let first_next = crate::api::catalog::days_from_civil(year, month + 1, 1);
    let last = first_next - 1;
    // 1970-01-01 was a Thursday: weekday 0 = Sunday
    let weekday = (last + 4).rem_euclid(7);
    ((last - weekday) * 86_400 + 3600) * 1000
}

pub fn unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::catalog::parse_iso_ms;

    #[test]
    fn danish_time() {
        let at = |s: &str| danish_clock(parse_iso_ms(s).unwrap());
        assert_eq!(at("2026-12-03T19:05:00Z"), "20:05");
        assert_eq!(at("2026-07-01T22:30:00Z"), "00:30");
        // 2026: summer time from 29 March 01:00 UTC to 25 October 01:00 UTC
        assert_eq!(at("2026-03-29T00:59:00Z"), "01:59");
        assert_eq!(at("2026-03-29T01:00:00Z"), "03:00");
        assert_eq!(at("2026-10-25T00:59:00Z"), "02:59");
        assert_eq!(at("2026-10-25T01:00:00Z"), "02:00");
    }
}
