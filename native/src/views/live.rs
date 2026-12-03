//! The Live section: the TV's media server plays the channel into the exported video window under the app's
//! surface, which is transparent here but for the channel bar at the bottom (src/media.rs). The app shell starts
//! playback when Live shows and stops it (unloads the media) when Live is left. Keys: CH+/CH− and Left/Right zap,
//! OK shows or hides the bar, Up goes to the menu (the shell), Back to Forside; the number keys 1-4 (the shell)
//! pick a channel from anywhere. The live agent's channel list with now/next replaces this screen later.

use crate::ui::gfx::{rect, rgba, white};
use crate::ui::theme::*;
use crate::ui::view::{Action, Ctx, Key, View};
use std::time::{Duration, Instant};

/// How long the channel bar stays after a zap or OK
const BAR_FOR: Duration = Duration::from_secs(5);

pub struct LiveView {
    bar_until: Instant,
    /// What the bar last showed (the media thread changes the status without waking the loop)
    seen: String,
}

impl Default for LiveView {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveView {
    pub fn new() -> LiveView {
        LiveView { bar_until: Instant::now() + BAR_FOR, seen: String::new() }
    }

    fn bar(&mut self, ctx: &mut Ctx) {
        self.bar_until = Instant::now() + BAR_FOR;
        ctx.animate(BAR_FOR + Duration::from_millis(100));
    }

    fn line(ctx: &Ctx) -> String {
        let st = &ctx.live.status;
        if !st.error.is_empty() {
            format!("Fejl: {}", st.error)
        } else {
            match (st.picture_ms, st.started_ms) {
                (Some(ms), _) => format!("{}p · {} fps · billede efter {} ms", st.height, st.frame_rate.round() as i32, ms),
                (None, Some(_)) => "Starter…".to_string(),
                _ => "Indlæser…".to_string(),
            }
        }
    }
}

impl View for LiveView {
    fn show(&mut self, ctx: &mut Ctx) {
        self.bar(ctx);
    }

    fn update(&mut self, ctx: &mut Ctx) {
        let now = format!("{}|{}|{}", ctx.live.index, ctx.live.channels.len(), Self::line(ctx));
        if now != self.seen {
            self.seen = now;
            ctx.animate(Duration::from_millis(100));
        }
    }

    fn draw(&mut self, ctx: &mut Ctx) {
        let live = ctx.live;
        let st = &live.status;
        let show = Instant::now() < self.bar_until || st.state != "spiller" || st.picture_ms.is_none() || live.channels.is_empty();
        if !show {
            return;
        }
        ctx.gfx.gradient_v(rect(0, 700, W, 120), rgba(0, 0, 0, 255), 0.0, 0.78);
        ctx.gfx.fill(rect(0, 820, W, 260), rgba(0, 0, 0, 200));
        ctx.gfx.fill(rect(96, 868, 10, 72), rgba(230, 0, 60, 255));
        let (title, line) = if live.channels.is_empty() {
            let line = if live.error.is_empty() { "Henter kanaler…".to_string() } else { format!("Fejl: {}", live.error) };
            ("Live".to_string(), line)
        } else {
            let i = live.index.min(live.channels.len() - 1);
            (format!("{}  {}", i + 1, live.channels[i].title), Self::line(ctx))
        };
        ctx.gfx.text(F_BIG, &title, 128, 866, white(1.0));
        ctx.gfx.text(F_TEXT, &line, 128, 950, rgba(190, 190, 205, 255));
        let help = "CH+/CH− eller ←/→ skifter kanal · Op: menuen · Back: Forside";
        let w = ctx.gfx.measure(F_TEXT, help);
        ctx.gfx.text(F_TEXT, help, W - 96 - w, 950, rgba(190, 190, 205, 255));
    }

    fn key(&mut self, ctx: &mut Ctx, key: Key) -> bool {
        let n = ctx.live.channels.len();
        match key {
            Key::ChUp | Key::Right | Key::ChDown | Key::Left if n > 0 => {
                let step = if matches!(key, Key::ChUp | Key::Right) { 1 } else { n - 1 };
                ctx.act(Action::Zap((ctx.live.index + step) % n));
                self.bar(ctx);
                true
            }
            Key::Ok | Key::Down => {
                if key == Key::Ok && Instant::now() < self.bar_until {
                    self.bar_until = Instant::now();
                } else {
                    self.bar(ctx);
                }
                ctx.animate(Duration::from_millis(100));
                true
            }
            _ => false,
        }
    }

    fn transparent(&self) -> bool {
        true
    }

    /// The picture is left free: the menu shows only while it has the focus
    fn menu_hidden(&self) -> bool {
        true
    }
}
