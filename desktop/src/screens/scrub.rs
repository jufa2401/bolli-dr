//! Scrubbing in the on-demand player (`native/docs/scrubbing.md`), the desktop's side: the shared state machine
//! (`core::scrub::Scrubber`) on the keys, the shared preview (`core::thumbs::Preview`) for the keys and the pointer,
//! and the card drawn over the progress bar: the keyframe at the target (256x144) with its time and, for the keys,
//! how far it is from where the picture holds ("+1:30").
//!
//! Keys work as on the TV: Left/Right hold the picture and move the target in growing steps, one exact seek and play
//! when the presses rest or on Return/Space, Escape undoes. The pointer: hovering the bar shows the keyframe and the
//! time under the pointer, a press starts a drag (the card follows), the release seeks once there; the play state
//! stays as it was (a click on a bar is not a "play").

use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use justin_dr_core::jobs::Jobs;
use justin_dr_core::scrub::Scrubber;
use justin_dr_core::thumbs::{AHEAD, Preview, State};
use justin_dr_core::vod::clock;

use crate::theme;

/// The card's picture (16:9)
pub const CARD_W: f32 = 256.0;
pub const CARD_H: f32 = 144.0;
/// From the card's bottom edge to the bar's centre line
const ABOVE_BAR: f32 = 30.0;

/// What the pointer does on the bar (share: 0..1 of its length)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarMouse {
    Move(f32),
    Leave,
    Down(f32),
    /// Released (over the bar or anywhere else while dragging)
    Up(f32),
}

/// What a pointer event asks of the player
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerSeek {
    None,
    /// The drag ended: one exact seek to this many seconds
    To(f64),
}

/// The scrub of the desktop player
#[derive(Default)]
pub struct DeskScrub {
    pub keys: Scrubber,
    pub preview: Preview,
    /// The pointer over the bar (share), and whether a drag runs
    pointer: Option<f32>,
    dragging: bool,
    /// The shown frame as an image, by keyframe index
    image: Option<(usize, Arc<Image>)>,
}

impl DeskScrub {
    /// A new title (its HLS master's address; None: an MP4 or archive, no preview)
    pub fn title(&mut self, master: Option<&str>) {
        self.keys.reset();
        match master {
            Some(m) => self.preview.open(m),
            None => self.preview.close(),
        }
        self.pointer = None;
        self.dragging = false;
        self.image = None;
    }

    pub fn close(&mut self) {
        self.title(None);
    }

    pub fn active(&self) -> bool {
        self.keys.active()
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// A Left/Right press while the picture runs: the new target (seconds)
    pub fn press(&mut self, jobs: &Jobs, dir: i32, now_ms: u64, current: f64, duration: f64, playing: bool) -> f64 {
        let target = self.keys.press(now_ms, dir, current, duration, playing);
        self.preview.want(jobs, target, &self.keys.ahead(AHEAD));
        target
    }

    /// The keys' scrub ended: the card goes unless the pointer is on the bar
    pub fn ended(&mut self) {
        if self.pointer.is_none() {
            self.preview.stop();
        }
    }

    /// The pointer on the bar; what the player should do (duration: seconds, 0 = unknown: nothing to preview)
    pub fn mouse(&mut self, jobs: &Jobs, ev: BarMouse, duration: f64) -> PointerSeek {
        let at = |s: f32| s.clamp(0.0, 1.0) as f64 * duration;
        match ev {
            BarMouse::Move(s) => {
                self.pointer = Some(s.clamp(0.0, 1.0));
                if duration > 0.0 && !self.keys.active() {
                    self.preview.want(jobs, at(s), &[]);
                }
                PointerSeek::None
            }
            BarMouse::Down(s) => {
                self.dragging = duration > 0.0;
                self.mouse(jobs, BarMouse::Move(s), duration)
            }
            BarMouse::Up(s) => {
                let was = std::mem::take(&mut self.dragging);
                if was { PointerSeek::To(at(s).min((duration - 1.0).max(0.0))) } else { PointerSeek::None }
            }
            BarMouse::Leave => {
                if !self.dragging {
                    self.pointer = None;
                    if !self.keys.active() {
                        self.preview.stop();
                    }
                }
                PointerSeek::None
            }
        }
    }

    /// Every update: the preview's finished work; true when what shows changed
    pub fn update(&mut self, jobs: &Jobs) -> bool {
        self.preview.update(jobs)
    }

    pub fn sig(&self) -> String {
        format!(
            "{:?}|{:?}|{:?}|{:?}|{}",
            self.keys.target().map(|t| t as i64),
            self.pointer.map(|p| (p * 2000.0) as i32),
            self.preview.frame().map(|f| f.index),
            self.preview.state(),
            self.dragging
        )
    }

    /// Where the card shows (share of the bar) and the time and line under its picture: the keys' target first, else
    /// the pointer (duration: seconds)
    pub fn card(&self, duration: f64) -> Option<(f32, String, Option<String>)> {
        if let (Some(t), Some(s)) = (self.keys.target(), self.keys.share()) {
            return Some((s, clock(t), self.keys.delta()));
        }
        let p = self.pointer.filter(|_| duration > 0.0)?;
        Some((p, clock(p as f64 * duration), None))
    }

    fn image(&mut self) -> Option<Arc<Image>> {
        let f = self.preview.frame()?;
        if self.image.as_ref().map(|i| i.0) != Some(f.index) {
            self.image = Some((f.index, Arc::new(Image::from_bytes(ImageFormat::Bmp, f.to_bmp()))));
        }
        self.image.as_ref().map(|i| i.1.clone())
    }

    /// The card, absolutely placed in the bar's own box (bar_w: its width), or None when nothing scrubs or hovers
    pub fn render(&mut self, bar_w: f32, duration: f64) -> Option<AnyElement> {
        let (share, time, delta) = self.card(duration)?;
        let with_picture = self.preview.state() != State::Absent;
        let picture = if with_picture { Some(self.image()) } else { None };
        let x = card_left(share, bar_w);
        let pic_h = if with_picture { CARD_H + 6.0 } else { 0.0 };
        let card = div()
            .absolute()
            .left(px(x))
            .bottom(px(ABOVE_BAR))
            .w(px(CARD_W + 6.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .when(with_picture, |d| {
                d.child(
                    div()
                        .w(px(CARD_W + 6.0))
                        .h(px(pic_h))
                        .p(px(3.0))
                        .rounded(px(8.0))
                        .bg(theme::white(0.92))
                        .child(match picture.flatten() {
                            Some(src) => img(src).w(px(CARD_W)).h(px(CARD_H)).rounded(px(5.0)).object_fit(ObjectFit::Cover).into_any_element(),
                            None => div().w(px(CARD_W)).h(px(CARD_H)).rounded(px(5.0)).bg(theme::black(0.85)).into_any_element(),
                        }),
                )
            })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(2.0))
                    .rounded(px(8.0))
                    .bg(theme::black(0.6))
                    .child(div().text_size(px(24.0)).font_weight(FontWeight::BOLD).child(time))
                    .when_some(delta, |d, t| d.child(div().text_size(px(15.0)).text_color(theme::white(0.7)).child(t))),
            );
        Some(card.into_any_element())
    }
}

/// The card's left edge in the bar's box: centred on the share, kept within the bar
pub fn card_left(share: f32, bar_w: f32) -> f32 {
    let w = CARD_W + 6.0;
    (share.clamp(0.0, 1.0) * bar_w - w / 2.0).clamp(0.0, (bar_w - w).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::{BarMouse, DeskScrub, PointerSeek, card_left};
    use justin_dr_core::jobs::Jobs;
    use justin_dr_core::net::Net;

    #[test]
    fn the_card_follows_the_share_inside_the_bar() {
        assert_eq!(card_left(0.5, 1000.0), 500.0 - 131.0);
        assert_eq!(card_left(0.0, 1000.0), 0.0);
        assert_eq!(card_left(1.0, 1000.0), 1000.0 - 262.0);
        assert_eq!(card_left(0.5, 100.0), 0.0);
    }

    #[test]
    fn hover_previews_and_a_drag_seeks_once_on_release() {
        let jobs = Jobs::new(Net::new(), 0);
        let mut s = DeskScrub::default();
        s.title(Some("https://example.invalid/master.m3u8"));
        assert_eq!(s.mouse(&jobs, BarMouse::Move(0.25), 3600.0), PointerSeek::None);
        assert_eq!(s.card(3600.0).map(|c| c.1), Some("15:00".to_string()));
        // Releasing without a press is not a seek
        assert_eq!(s.mouse(&jobs, BarMouse::Up(0.25), 3600.0), PointerSeek::None);
        assert_eq!(s.mouse(&jobs, BarMouse::Down(0.5), 3600.0), PointerSeek::None);
        assert!(s.dragging());
        // Out of the bar while dragging: the card stays
        s.mouse(&jobs, BarMouse::Leave, 3600.0);
        assert!(s.card(3600.0).is_some());
        assert_eq!(s.mouse(&jobs, BarMouse::Up(0.75), 3600.0), PointerSeek::To(2700.0));
        assert!(!s.dragging());
        // The end: a second before it
        s.mouse(&jobs, BarMouse::Down(1.0), 3600.0);
        assert_eq!(s.mouse(&jobs, BarMouse::Up(1.0), 3600.0), PointerSeek::To(3599.0));
        s.mouse(&jobs, BarMouse::Leave, 3600.0);
        assert!(s.card(3600.0).is_none());
        // Unknown duration: no drag, no card
        s.mouse(&jobs, BarMouse::Down(0.5), 0.0);
        assert_eq!(s.mouse(&jobs, BarMouse::Up(0.5), 0.0), PointerSeek::None);
    }

    #[test]
    fn the_keys_target_wins_over_the_pointer() {
        let jobs = Jobs::new(Net::new(), 0);
        let mut s = DeskScrub::default();
        s.title(Some("https://example.invalid/master.m3u8"));
        s.mouse(&jobs, BarMouse::Move(0.9), 3600.0);
        s.press(&jobs, 1, 0, 600.0, 3600.0, true);
        let (share, time, delta) = s.card(3600.0).unwrap();
        assert!((share - 610.0 / 3600.0).abs() < 1e-6);
        assert_eq!((time.as_str(), delta.as_deref()), ("10:10", Some("+0:10")));
    }
}
