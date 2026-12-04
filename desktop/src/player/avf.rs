//! macOS: AVPlayer drawing into an AVPlayerLayer, in an NSView *below* GPUI's view (both are subviews of the window's
//! contentView; GPUI's window background is transparent). The view fills the window and is black; the player's
//! layer sits in it where the video goes (`set_video_rect`: full window, or the Live screen's preview box).
//! AVFoundation plays DR's HLS natively: live TS, on-demand fMP4 with separate audio renditions and AES-128 keys,
//! adaptive bitrate, hardware decode.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
use objc2_av_foundation::{
    AVLayerVideoGravityResizeAspect, AVPlayer, AVPlayerItemStatus, AVPlayerLayer, AVPlayerTimeControlStatus,
};
use objc2_core_graphics::CGColor;
use objc2_core_media::{CMTime, kCMTimeZero};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_quartz_core::{CALayer, CATransaction};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{PlayState, Player, PlayerEvent, Seek, StateTracker, Stats, VideoRect};

pub struct AvPlayer {
    mtm: MainThreadMarker,
    view: Retained<NSView>,
    layer: Retained<AVPlayerLayer>,
    player: Option<Retained<AVPlayer>>,
    tracker: StateTracker,
    rect: Option<VideoRect>,
    /// A start position to seek to once the item is ready (then it plays)
    pending_start: Option<f64>,
}

fn seconds(t: CMTime) -> Option<f64> {
    let s = unsafe { t.seconds() };
    s.is_finite().then_some(s)
}

/// `seekToTime:` lands on a keyframe (seconds off); zero tolerance lands on the time itself
fn seek_player(p: &AVPlayer, to: f64, how: Seek) {
    unsafe {
        let t = CMTime::with_seconds(to.max(0.0), 600);
        match how {
            Seek::Fast => p.seekToTime(t),
            Seek::Exact => p.seekToTime_toleranceBefore_toleranceAfter(t, kCMTimeZero, kCMTimeZero),
        }
    }
}

impl AvPlayer {
    pub fn new(window: &gpui_kit::Window) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
        let RawWindowHandle::AppKit(h) = handle.as_raw() else { return Err("not an AppKit window".into()) };
        // SAFETY: GPUI's AppKit handle is its live NSView (GPUIView) for the window's lifetime
        let gpui_view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        let content = unsafe { gpui_view.superview() }.ok_or("GPUI's view has no superview")?;

        // A black, layer-hosting view over the whole window; the player's layer goes inside it
        let view = NSView::initWithFrame(NSView::alloc(mtm), content.bounds());
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        let root = CALayer::new();
        let layer = unsafe { AVPlayerLayer::playerLayerWithPlayer(None) };
        unsafe {
            root.setBackgroundColor(Some(&CGColor::new_generic_gray(0.0, 1.0)));
            if let Some(g) = AVLayerVideoGravityResizeAspect {
                layer.setVideoGravity(g);
            }
            layer.setBackgroundColor(Some(&CGColor::new_generic_gray(0.0, 1.0)));
        }
        root.addSublayer(&layer);
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        // Below GPUI's view: the OSD and subtitles GPUI draws stay on top of the video
        content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
        Ok(AvPlayer { mtm, view, layer, player: None, tracker: StateTracker::default(), rect: None, pending_start: None })
    }

    fn error(&self) -> Option<String> {
        let item = unsafe { self.player.as_ref()?.currentItem() }?;
        if unsafe { item.status() } != AVPlayerItemStatus::Failed {
            return None;
        }
        Some(unsafe { item.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_else(|| "playback failed".into()))
    }

    /// A start position waits for the item to be ready: seek there, then play
    fn start_when_ready(&mut self) {
        let Some(start) = self.pending_start else { return };
        let Some(p) = &self.player else { return };
        let Some(item) = (unsafe { p.currentItem() }) else { return };
        if unsafe { item.status() } == AVPlayerItemStatus::ReadyToPlay {
            self.pending_start = None;
            // The resume position exactly, not the keyframe before it
            seek_player(p, start, Seek::Exact);
            unsafe { p.play() };
        }
    }
}

impl Player for AvPlayer {
    fn load(&mut self, url: &str) -> Result<(), String> {
        self.load_at(url, 0.0)
    }

    fn load_at(&mut self, url: &str, start: f64) -> Result<(), String> {
        let ns_url = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(|| format!("bad URL {url}"))?;
        let player = unsafe { AVPlayer::playerWithURL(&ns_url, self.mtm) };
        unsafe {
            if let Some(old) = &self.player {
                old.pause();
            }
            self.layer.setPlayer(Some(&player));
        }
        self.pending_start = (start > 0.0).then_some(start);
        if self.pending_start.is_none() {
            unsafe { player.play() };
        }
        self.player = Some(player);
        self.tracker = StateTracker::default();
        Ok(())
    }

    fn play(&mut self) {
        if let Some(p) = &self.player {
            unsafe { p.play() }
        }
    }

    fn pause(&mut self) {
        if let Some(p) = &self.player {
            unsafe { p.pause() }
        }
    }

    fn seek(&mut self, to: f64, how: Seek) {
        if self.pending_start.is_some() {
            self.pending_start = Some(to.max(0.0));
            return;
        }
        if let Some(p) = &self.player {
            seek_player(p, to, how);
        }
    }

    fn position(&self) -> Option<f64> {
        if let Some(s) = self.pending_start {
            return Some(s);
        }
        seconds(unsafe { self.player.as_ref()?.currentTime() })
    }

    fn duration(&self) -> Option<f64> {
        let item = unsafe { self.player.as_ref()?.currentItem() }?;
        seconds(unsafe { item.duration() }) // indefinite (NaN) for live
    }

    fn state(&self) -> PlayState {
        let Some(p) = &self.player else { return PlayState::Loading };
        if self.error().is_some() {
            return PlayState::Failed;
        }
        if self.pending_start.is_some() {
            return PlayState::Loading;
        }
        let ready = unsafe { self.layer.isReadyForDisplay() };
        if let (Some(pos), Some(dur)) = (self.position(), self.duration())
            && dur > 0.0
            && pos >= dur - 0.25
        {
            return PlayState::Ended;
        }
        match unsafe { p.timeControlStatus() } {
            AVPlayerTimeControlStatus::Playing if ready => PlayState::Playing,
            AVPlayerTimeControlStatus::Paused => PlayState::Paused,
            _ if ready => PlayState::Buffering,
            _ => PlayState::Loading,
        }
    }

    fn poll_events(&mut self) -> Vec<PlayerEvent> {
        self.start_when_ready();
        let mut out = Vec::new();
        if self.player.is_some() {
            let (state, error) = (self.state(), self.error());
            self.tracker.update(state, error, &mut out);
        }
        out
    }

    fn set_video_rect(&mut self, r: VideoRect) {
        if self.rect == Some(r) {
            return;
        }
        self.rect = Some(r);
        let h = self.view.bounds().size.height;
        // The hosting layer is not flipped: y counts from the bottom
        let y = h - (r.y + r.h) as f64;
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        self.layer.setFrame(NSRect::new(NSPoint::new(r.x as f64, y), NSSize::new(r.w as f64, r.h as f64)));
        CATransaction::commit();
    }

    fn stats(&self) -> Stats {
        let mut s = Stats::default();
        let Some(item) = self.player.as_ref().and_then(|p| unsafe { p.currentItem() }) else { return s };
        let size = unsafe { item.presentationSize() };
        if size.width > 0.0 {
            s.width = Some(size.width as u32);
            s.height = Some(size.height as u32);
        }
        if let Some(log) = unsafe { item.accessLog() } {
            let events = unsafe { log.events() };
            // One access-log event per variant switch; the counts add up over all of them
            let (mut dropped, mut stalls) = (0i64, 0i64);
            for e in events.iter() {
                dropped += unsafe { e.numberOfDroppedVideoFrames() }.max(0) as i64;
                stalls += unsafe { e.numberOfStalls() }.max(0) as i64;
            }
            s.dropped_frames = Some(dropped);
            s.stalls = Some(stalls);
            if let Some(last) = events.lastObject() {
                s.indicated_bitrate = Some(unsafe { last.indicatedBitrate() });
                s.observed_bitrate = Some(unsafe { last.observedBitrate() });
            }
        }
        s.decoder = Some("AVFoundation/VideoToolbox".into());
        s
    }

    fn stop(&mut self) {
        self.pending_start = None;
        if let Some(p) = self.player.take() {
            unsafe {
                p.pause();
                self.layer.setPlayer(None);
            }
        }
    }
}

impl Drop for AvPlayer {
    fn drop(&mut self) {
        self.stop();
        self.view.removeFromSuperview();
    }
}
