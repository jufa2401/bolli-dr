//! The Bolli DR dark theme (apps/bolli-dr/themes/bolli.css): the web app lays out in 1280x720 CSS pixels, which
//! are GPUI's logical pixels one to one.

use gpui_kit::{Hsla, Pixels, Rgba, px};

fn c(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }.into()
}

pub fn bg() -> Hsla {
    c(0, 0, 0, 1.0)
}
pub fn tile_bg() -> Hsla {
    c(0x1c, 0x1c, 0x1e, 1.0)
}
pub fn white(a: f32) -> Hsla {
    c(255, 255, 255, a)
}
pub fn black(a: f32) -> Hsla {
    c(0, 0, 0, a)
}
/// DR's live red (channelHexColour of DR1)
pub fn live_red() -> Hsla {
    c(0xe3, 0x06, 0x13, 1.0)
}

pub const PAD: Pixels = px(56.0);
pub const MENU_H: Pixels = px(64.0);
pub const TILE_W: f32 = 256.0;
pub const TILE_H: f32 = 144.0;
pub const TILE_GAP: Pixels = px(24.0);
pub const TILE_RADIUS: Pixels = px(10.0);
pub const RING: Pixels = px(3.0);
pub const ROW_TITLE: Pixels = px(21.0);
pub const MENU_TEXT: Pixels = px(19.0);
pub const TILE_TITLE: Pixels = px(16.0);
pub const SUBTITLE: Pixels = px(34.0);
