//! Tiles (src/dr/ui/tile.ts + bolli.css): artwork with a title under it, category cards with the label on the
//! image, text pills, "Se alle". Focus lifts the tile (scale 1.1) with a thin white ring; the title brightens and
//! moves down with it. `focus` is 0..1 (animated).

use super::gfx::{black, faded, grown, rect, rgba, scaled, white};
use super::theme::*;
use super::view::Ctx;
use super::widgets::draw_check;
use crate::api::catalog::{Item, RowKind};

/// Width of a tile in a row (text pills are as wide as their text)
pub fn tile_width(ctx: &mut Ctx, item: &Item, kind: RowKind) -> i32 {
    if kind == RowKind::Text { ctx.gfx.measure(F_PILL, &item.title) + 66 } else { tile_size(kind).w }
}

/// Draw item's tile with its top-left at x, y; alpha fades the whole tile (scrolled past the margin)
pub fn draw_tile(ctx: &mut Ctx, item: &Item, kind: RowKind, x: i32, y: i32, focus: f32, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let size = tile_size(kind);
    if kind == RowKind::Text {
        let w = tile_width(ctx, item, kind);
        let r = scaled(rect(x, y, w, size.h), 1.0 + 0.08 * focus);
        let bg = if focus > 0.5 { white(alpha) } else { white(0.12 * alpha) };
        ctx.gfx.round_fill(r, r.h / 2, bg);
        let fg = if focus > 0.5 { faded(rgba(0, 0, 0, 255), alpha) } else { white(0.85 * alpha) };
        let tw = ctx.gfx.measure(F_PILL, &item.title);
        ctx.gfx.text_in(F_PILL, &item.title, r.x + (r.w - tw) / 2, r.y, r.h, fg);
        return;
    }
    let frame = rect(x, y, size.w, size.h);
    let f = scaled(frame, 1.0 + (FOCUS_SCALE - 1.0) * focus);
    let radius = (TILE_RADIUS as f32 * (1.0 + 0.1 * focus)).round() as i32;
    ctx.gfx.round_fill(f, radius, faded(TILE_BG, alpha));
    let url = tile_image(item, kind);
    if let Some((tex, fade)) = ctx.images.get(&url) {
        ctx.gfx.image(tex, f, fade * alpha);
    }
    if item.list.is_some() {
        // "Se alle": the row's first image, dimmed, with the label over it
        ctx.gfx.fill(f, black(0.6 * alpha));
        let (t, c) = (item.title.as_str(), item.subtitle.as_str());
        let (lt, lc) = (ctx.gfx.line_height(F_MORE), ctx.gfx.line_height(F_MORE_COUNT));
        let top = f.y + (f.h - lt - 6 - lc) / 2;
        let tw = ctx.gfx.measure(F_MORE, t);
        ctx.gfx.text(F_MORE, t, f.x + (f.w - tw) / 2, top, white(alpha));
        let cw = ctx.gfx.measure(F_MORE_COUNT, c);
        ctx.gfx.text(F_MORE_COUNT, c, f.x + (f.w - cw) / 2, top + lt + 6, white(0.7 * alpha));
    } else if size.under == 0 {
        // No room under the image: the label goes on it, over a shade
        let shade = 84;
        ctx.gfx.gradient_v(rect(f.x, f.y + f.h - shade, f.w, shade), rgba(0, 0, 0, 255), 0.0, 0.7 * alpha);
        let label = ctx.gfx.fit(F_LABEL, &item.title, f.w - 42);
        let lh = ctx.gfx.line_height(F_LABEL);
        ctx.gfx.text(F_LABEL, &label, f.x + 21, f.y + f.h - 15 - lh, white(alpha));
    }
    if item.progress > 0.0 {
        // "Se videre": how far it is watched
        let bar = rect(f.x + 18, f.y + f.h - 21, f.w - 36, 6);
        ctx.gfx.round_fill(bar, 3, white(0.35 * alpha));
        ctx.gfx.round_fill(rect(bar.x, bar.y, (bar.w as f32 * item.progress.min(1.0)) as i32, bar.h), 3, white(alpha));
    }
    if item.seen {
        // Finished: a check on a dark disc, top right
        let d = 42;
        let disc = rect(f.x + f.w - d - 12, f.y + 12, d, d);
        ctx.gfx.round_fill(disc, d / 2, black(0.72 * alpha));
        draw_check(ctx.gfx, disc.x + (d - 21) / 2 - 1, disc.y + (d - 21) / 2 - 2, white(alpha));
    }
    if !item.badge.is_empty() {
        // Where the user is in the season: a dark pill, top left
        let tw = ctx.gfx.measure(F_BADGE, &item.badge);
        let pill = rect(f.x + 12, f.y + 12, tw + 30, 40);
        ctx.gfx.round_fill(pill, 20, black(0.78 * alpha));
        ctx.gfx.text_in(F_BADGE, &item.badge, pill.x + 15, pill.y, pill.h, white(alpha));
    }
    ctx.gfx.round_corners(f, radius, BG);
    if focus > 0.0 {
        ctx.gfx.round_ring(grown(f, RING), radius + RING, RING, white(0.9 * focus * alpha));
    }
    if size.under > 0 {
        let title = ctx.gfx.fit(F_TILE, &item.title, size.w);
        let ty = y + size.h + (12.0 * focus) as i32;
        ctx.gfx.text_in(F_TILE, &title, x, ty, size.under, white((0.6 + 0.4 * focus) * alpha));
    }
}
