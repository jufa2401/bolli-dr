//! macOS: AVPlayer drawing into an AVPlayerLayer that sits in an NSView *below* GPUI's view (both are subviews of
//! the window's contentView; GPUI's window background is transparent). AVFoundation plays DR's HLS natively: live
//! TS, on-demand fMP4 with separate audio renditions and AES-128 keys, adaptive bitrate, hardware decode.

use objc2::{MainThreadMarker, MainThreadOnly};
use objc2::rc::Retained;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
use objc2_av_foundation::{
    AVLayerVideoGravityResizeAspect, AVPlayer, AVPlayerItemStatus, AVPlayerLayer, AVPlayerTimeControlStatus,
};
use objc2_core_graphics::CGColor;
use objc2_core_media::CMTime;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{PlayState, Player, PlayerEvent, StateTracker, Stats, VideoRect};

pub struct AvPlayer {
    mtm: MainThreadMarker,
    view: Retained<NSView>,
    layer: Retained<AVPlayerLayer>,
    player: Option<Retained<AVPlayer>>,
    tracker: StateTracker,
    rect: Option<VideoRect>,
}

fn seconds(t: CMTime) -> Option<f64> {
    let s = unsafe { t.seconds() };
    s.is_finite().then_some(s)
}

impl AvPlayer {
    pub fn new(window: &gpui_kit::Window) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
        let RawWindowHandle::AppKit(h) = handle.as_raw() else { return Err("not an AppKit window".into()) };
        // SAFETY: GPUI's AppKit handle is its live NSView (GPUIView) for the window's lifetime
        let gpui_view: &NSView = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        let content = unsafe { gpui_view.superview() }.ok_or("GPUI's view has no superview")?;

        let view = NSView::initWithFrame(NSView::alloc(mtm), content.bounds());
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        let layer = unsafe { AVPlayerLayer::playerLayerWithPlayer(None) };
        unsafe {
            if let Some(g) = AVLayerVideoGravityResizeAspect {
                layer.setVideoGravity(g);
            }
            layer.setBackgroundColor(Some(&CGColor::new_generic_gray(0.0, 1.0)));
        }
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        // Below GPUI's view: the OSD and subtitles GPUI draws stay on top of the video
        content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
        Ok(AvPlayer { mtm, view, layer, player: None, tracker: StateTracker::default(), rect: None })
    }

    fn error(&self) -> Option<String> {
        let item = unsafe { self.player.as_ref()?.currentItem() }?;
        if unsafe { item.status() } != AVPlayerItemStatus::Failed {
            return None;
        }
        Some(unsafe { item.error() }.map(|e| e.localizedDescription().to_string()).unwrap_or_else(|| "playback failed".into()))
    }
}

impl Player for AvPlayer {
    fn load(&mut self, url: &str) -> Result<(), String> {
        let ns_url = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(|| format!("bad URL {url}"))?;
        let player = unsafe { AVPlayer::playerWithURL(&ns_url, self.mtm) };
        unsafe {
            self.layer.setPlayer(Some(&player));
            player.play();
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

    fn seek(&mut self, to: f64) {
        if let Some(p) = &self.player {
            unsafe { p.seekToTime(CMTime::with_seconds(to, 600)) }
        }
    }

    fn position(&self) -> Option<f64> {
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
        let mut out = Vec::new();
        let (state, error) = (self.state(), self.error());
        self.tracker.update(state, error, &mut out);
        out
    }

    fn set_video_rect(&mut self, r: VideoRect) {
        if self.rect == Some(r) {
            return;
        }
        self.rect = Some(r);
        let Some(content) = (unsafe { self.view.superview() }) else { return };
        let h = content.bounds().size.height;
        // AppKit's contentView is not flipped: y counts from the bottom
        let y = if content.isFlipped() { r.y as f64 } else { h - (r.y + r.h) as f64 };
        self.view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
        self.view.setFrame(NSRect::new(NSPoint::new(r.x as f64, y), NSSize::new(r.w as f64, r.h as f64)));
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
