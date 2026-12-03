//! Sections that come in later phases (Guide, Søg, Konto, Indstillinger): their title and "Kommer snart."

use crate::ui::gfx::white;
use crate::ui::theme::*;
use crate::ui::view::{Ctx, Key, View};

pub struct SoonView {
    title: &'static str,
}

impl SoonView {
    pub fn new(title: &'static str) -> SoonView {
        SoonView { title }
    }
}

impl View for SoonView {
    fn draw(&mut self, ctx: &mut Ctx) {
        ctx.gfx.text(F_PAGE_TITLE, self.title, PAD, 180, white(1.0));
        ctx.gfx.text(F_STATUS, "Kommer snart.", PAD, 264, white(0.6));
    }

    fn key(&mut self, _ctx: &mut Ctx, _key: Key) -> bool {
        false
    }
}
