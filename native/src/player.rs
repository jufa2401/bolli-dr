//! Live playback: a fetch thread (playlist -> segments, demuxed while they download) and a feeder thread that owns
//! NDL and releases each video access unit and each decoded audio frame at its time on one clock. NDL's ES player
//! shows frames as they arrive, so the feeder is the clock: anchored at the first IDR picture of a zap.

use crate::aac::{self, AacDecoder};
use crate::hls;
use crate::ndl::{self, Shape};
use crate::net::Net;
use crate::ts::{self, Demux, Kind, Unit};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Start this many segments back from the live edge (DR's live playlists hold 3 of 6 s)
const START_BACK: usize = 2;
/// The first picture is shown this long after it arrived, so the audio of the same moment is in by then
const PREROLL: Duration = Duration::from_millis(60);
/// A picture this late holds the clock back instead of being caught up with; this late counts as a stop
const LATE_SHIFT: Duration = Duration::from_millis(40);
const STALL_COUNT: Duration = Duration::from_millis(200);
/// The clock starts once this much video from the first IDR is in, or after START_WAIT
const START_BUFFER_TICKS: i64 = 90_000 * 4 / 10;
const START_WAIT: Duration = Duration::from_millis(1500);
/// Default head start of pictures into NDL's render queue
pub const VIDEO_LEAD_MS: i64 = 60;
/// Demuxed units held ahead in the fetch channel (backpressure on the download)
const CHANNEL_UNITS: usize = 600;
/// Messages taken from the fetch channel per feeder pass
const INTAKE_PER_PASS: usize = 24;

pub enum Cmd {
    Play { master: String, max_height: u32 },
    Stop,
    /// Audio this many ms earlier (+) or later (-) than its timestamp says
    AvOffset(i64),
    /// Pictures this many ms before their time
    VideoLead(i64),
    Quit,
}

#[derive(Clone, Default, Debug)]
pub struct Status {
    pub state: String,
    pub error: String,
    /// From the zap to the first picture handed to the decoder
    pub first_frame_ms: Option<u64>,
    pub width: i32,
    pub height: i32,
    pub frame_rate: f32,
    pub video_fed: u64,
    pub audio_fed: u64,
    pub stalls: u64,
    /// Seconds of video waiting in the feeder
    pub ahead_s: f32,
    pub av_offset_ms: i64,
    pub video_lead_ms: i64,
}

#[derive(Default)]
struct Stats {
    video: u64,
    audio: u64,
    audio_errors: u64,
    late_max_us: u64,
    late_sum_us: u64,
    gap_max_us: u64,
    last_feed: Option<Instant>,
}

enum Msg {
    Variant { width: u32, height: u32, frame_rate: f32 },
    /// A video access unit
    Unit(Unit),
    /// A decoded audio frame (decoded on the fetch thread, so the feeder never stalls on a segment's worth of it)
    Pcm { ts: u64, rate: u32, pcm: Vec<i16> },
    Error(String),
}

struct Fetch {
    stop: Arc<AtomicBool>,
    rx: Receiver<Msg>,
}

impl Drop for Fetch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Each channel's chosen variant (master URL -> variant), so a zap goes straight to the media playlist
type Variants = Arc<Mutex<HashMap<String, hls::Variant>>>;

pub struct Player {
    tx: Sender<Cmd>,
    variants: Variants,
    net: Net,
    pub status: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn spawn(app_id: String, net: Net) -> Player {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status { state: "starter".into(), ..Default::default() }));
        let st = status.clone();
        let variants: Variants = Arc::new(Mutex::new(HashMap::new()));
        let (v, n) = (variants.clone(), net.clone());
        let thread = std::thread::Builder::new()
            .name("feeder".into())
            .spawn(move || feeder(app_id, n, v, rx, st))
            .expect("feeder thread");
        Player { tx, variants, net, status, thread: Some(thread) }
    }

    /// Reads each master's variant and media playlist in the background: the variant is remembered, and the TLS
    /// connection to each channel's host is open by the time it is zapped to
    pub fn prewarm(&self, masters: Vec<String>, max_height: u32) {
        for master in masters {
            let (net, variants) = (self.net.clone(), self.variants.clone());
            std::thread::spawn(move || {
                let t = Instant::now();
                let Ok(text) = net.text(&master) else { return };
                let list = hls::parse_master(&text, &master);
                let Some(v) = hls::pick(&list, max_height).cloned() else { return };
                let _ = net.text(&v.url);
                variants.lock().unwrap().entry(master.clone()).or_insert(v);
                crate::log(&format!("prewarmed {} in {} ms", master.rsplit('/').nth(1).unwrap_or("?"), t.elapsed().as_millis()));
            });
        }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn set(status: &Mutex<Status>, f: impl FnOnce(&mut Status)) {
    f(&mut status.lock().unwrap());
}

fn feeder(app_id: String, net: Net, variants: Variants, cmds: Receiver<Cmd>, status: Arc<Mutex<Status>>) {
    let mut out = match ndl::Player::new(&app_id) {
        Ok(p) => p,
        Err(e) => {
            crate::log(&format!("NDL: {e}"));
            set(&status, |s| {
                s.state = "fejl".into();
                s.error = e;
            });
            return;
        }
    };
    crate::log("NDL ready");
    let mut fetch: Option<Fetch> = None;
    let mut video: VecDeque<Unit> = VecDeque::new();
    let mut audio: VecDeque<(u64, Vec<i16>)> = VecDeque::new();
    let mut sound_rate: u32 = 48000;
    // (host time, media time) of the clock's start
    let mut anchor: Option<(Instant, u64)> = None;
    let mut last_video_ts: Option<u64> = None;
    let mut zap_at = Instant::now();
    let mut first_frame = false;
    let mut variant: Option<(i32, i32)> = None;
    let mut av_offset_ms: i64 = 0;
    // Pictures go to the decoder this much before their time, so its queue never runs dry
    let mut video_lead_ms: i64 = VIDEO_LEAD_MS;
    // The first IDR of a zap (the clock starts from it) and when it came
    let mut start_ts: Option<u64> = None;
    let mut idr_at = Instant::now();
    // A command that arrived while the feeder slept
    let mut pending: VecDeque<Cmd> = VecDeque::new();
    let mut stats = Stats::default();
    let mut stats_at = Instant::now();

    loop {
        // Commands
        loop {
            let next = match pending.pop_front() {
                Some(c) => Ok(c),
                None => cmds.try_recv(),
            };
            match next {
                Ok(Cmd::Play { master, max_height }) => {
                    fetch = None;
                    video.clear();
                    audio.clear();
                    anchor = None;
                    start_ts = None;
                    last_video_ts = None;
                    first_frame = false;
                    zap_at = Instant::now();
                    out.flush();
                    let stop = Arc::new(AtomicBool::new(false));
                    let (tx, rx) = mpsc::sync_channel(CHANNEL_UNITS);
                    let (n, s, v) = (net.clone(), stop.clone(), variants.clone());
                    std::thread::spawn(move || {
                        if let Err(e) = fetch_live(&n, &v, &master, max_height, &s, &tx) {
                            let _ = tx.send(Msg::Error(e));
                        }
                    });
                    fetch = Some(Fetch { stop, rx });
                    set(&status, |s| {
                        s.state = "indlæser".into();
                        s.error.clear();
                        s.first_frame_ms = None;
                        s.video_fed = 0;
                        s.audio_fed = 0;
                    });
                }
                Ok(Cmd::Stop) => {
                    fetch = None;
                    video.clear();
                    audio.clear();
                    anchor = None;
                    out.unload();
                    set(&status, |s| s.state = "stoppet".into());
                }
                Ok(Cmd::AvOffset(ms)) => {
                    av_offset_ms = ms;
                    set(&status, |s| s.av_offset_ms = ms);
                }
                Ok(Cmd::VideoLead(ms)) => {
                    video_lead_ms = ms.max(0);
                    set(&status, |s| s.video_lead_ms = video_lead_ms);
                }
                Ok(Cmd::Quit) | Err(TryRecvError::Disconnected) => {
                    fetch = None;
                    out.unload();
                    return;
                }
                Err(TryRecvError::Empty) => break,
            }
        }

        // What the download has demuxed
        let mut ended = false;
        if let Some(f) = &fetch {
            // A little per pass: a whole segment arriving at once must not hold up the pictures that are due
            let mut taken = 0;
            while video.len() < 400 && taken < INTAKE_PER_PASS {
                taken += 1;
                match f.rx.try_recv() {
                    Ok(Msg::Variant { width, height, frame_rate }) => {
                        variant = Some((width as i32, height as i32));
                        set(&status, |s| {
                            s.width = width as i32;
                            s.height = height as i32;
                            s.frame_rate = frame_rate;
                        });
                    }
                    Ok(Msg::Unit(u)) => match u.kind {
                        Kind::Video => {
                            let Some(t) = u.ts() else { continue };
                            if start_ts.is_none() {
                                // A decoder starts at an IDR picture; the clock starts once START_BUFFER of video
                                // from it is in (or START_WAIT passed), so a slow first download is not played in
                                // bursts
                                if !ts::is_idr(&u.data) {
                                    continue;
                                }
                                let (w, h) = variant.unwrap_or((1920, 1080));
                                let shape = Shape {
                                    width: w,
                                    height: h,
                                    rate: sound_rate,
                                    channels: 2,
                                };
                                if let Err(e) = out.load(shape) {
                                    crate::log(&e);
                                    set(&status, |s| {
                                        s.state = "fejl".into();
                                        s.error = e;
                                    });
                                    continue;
                                }
                                start_ts = Some(t);
                                idr_at = Instant::now();
                            } else if let Some(last) = last_video_ts {
                                // A jump in the stream's clock (a new programme feed): start the clock again here
                                let d = ts::ts_diff(last, t);
                                if !(-90_000 * 2..=90_000 * 10).contains(&d) {
                                    crate::log(&format!("discontinuity {d}"));
                                    anchor = Some((Instant::now() + PREROLL, t));
                                    start_ts = Some(t);
                                    audio.clear();
                                }
                            }
                            last_video_ts = Some(t);
                            video.push_back(u);
                        }
                        Kind::Audio => {}
                    },
                    Ok(Msg::Pcm { ts: at, rate, pcm }) => {
                        sound_rate = rate;
                        if let Some(start) = start_ts {
                            if ts::ts_diff(start, at) >= 0 {
                                audio.push_back((at, pcm));
                            }
                        }
                    }
                    Ok(Msg::Error(e)) => {
                        crate::log(&format!("fetch: {e}"));
                        set(&status, |s| {
                            s.state = "fejl".into();
                            s.error = e;
                        });
                        ended = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
        }
        if ended {
            fetch = None;
        }

        // Start the clock once enough is buffered
        if anchor.is_none() {
            if let (Some(start), Some(back)) = (start_ts, video.back().and_then(|u| u.ts())) {
                let span = ts::ts_diff(start, back);
                if span >= START_BUFFER_TICKS || idr_at.elapsed() >= START_WAIT {
                    crate::log(&format!("clock starts with {} ms buffered, {} ms after the IDR", span / 90, idr_at.elapsed().as_millis()));
                    anchor = Some((Instant::now() + PREROLL, start));
                }
            }
        }

        // Release what is due
        let now = Instant::now();
        let mut next_due: Option<Instant> = None;
        if let Some((host, media)) = anchor {
            let due = |t: u64, early_ms: i64| -> Instant {
                let ms = ts::ts_diff(media, t) / 90 - early_ms;
                if ms >= 0 { host + Duration::from_millis(ms as u64) } else { host - Duration::from_millis((-ms) as u64) }
            };
            while let Some(u) = video.front() {
                let t = u.ts().unwrap_or(media);
                let d = due(t, video_lead_ms);
                if d > now {
                    next_due = Some(d);
                    break;
                }
                let late = now.duration_since(d);
                if late > LATE_SHIFT {
                    // The picture came too late (the download fell behind): hold the clock back by that much rather
                    // than catching up in a burst; the sound moves with it
                    if let Some((host, m)) = anchor {
                        anchor = Some((host + late, m));
                    }
                    if late > STALL_COUNT {
                        crate::log(&format!("late picture: clock held back {} ms", late.as_millis()));
                        set(&status, |s| s.stalls += 1);
                    }
                    next_due = Some(now);
                    break;
                }
                let u = video.pop_front().unwrap();
                let late = late.as_micros() as u64;
                stats.late_max_us = stats.late_max_us.max(late);
                stats.late_sum_us += late;
                stats.video += 1;
                if let Some(prev) = stats.last_feed {
                    stats.gap_max_us = stats.gap_max_us.max(now.duration_since(prev).as_micros() as u64);
                }
                stats.last_feed = Some(now);
                if !out.video(&u.data) {
                    crate::log(&format!("video feed: {}", out.error()));
                }
                if !first_frame {
                    first_frame = true;
                    let ms = zap_at.elapsed().as_millis() as u64;
                    crate::log(&format!("first picture fed after {ms} ms"));
                    set(&status, |s| {
                        s.first_frame_ms = Some(ms);
                        s.state = "spiller".into();
                    });
                }
                set(&status, |s| s.video_fed += 1);
            }
            let (host, media) = anchor.unwrap();
            let due = |t: u64, early_ms: i64| -> Instant {
                let ms = ts::ts_diff(media, t) / 90 - early_ms;
                if ms >= 0 { host + Duration::from_millis(ms as u64) } else { host - Duration::from_millis((-ms) as u64) }
            };
            while let Some((t, _)) = audio.front() {
                let d = due(*t, av_offset_ms);
                if d > now {
                    next_due = Some(next_due.map_or(d, |n| n.min(d)));
                    break;
                }
                let (_, pcm) = audio.pop_front().unwrap();
                if !out.audio(&pcm) {
                    stats.audio_errors += 1;
                }
                stats.audio += 1;
                set(&status, |s| s.audio_fed += 1);
            }
            let ahead = match (video.front().and_then(|u| u.ts()), video.back().and_then(|u| u.ts())) {
                (Some(a), Some(b)) => ts::ts_diff(a, b) as f32 / 90_000.0,
                _ => 0.0,
            };
            set(&status, |s| s.ahead_s = ahead);
        }

        // Every 2 s: how evenly pictures went in and how full NDL's queues are
        if stats_at.elapsed() >= Duration::from_secs(2) && stats.video > 0 {
            crate::log(&format!(
                "feed: {} pictures, {} sound frames ({} refused), late avg {} us max {} us, gap max {} ms, render queue {}, sound free {} B, ahead {:.1} s",
                stats.video,
                stats.audio,
                stats.audio_errors,
                stats.late_sum_us / stats.video,
                stats.late_max_us,
                stats.gap_max_us / 1000,
                out.queued_frames(),
                out.audio_free(),
                video.front().and_then(|a| a.ts()).zip(video.back().and_then(|b| b.ts())).map(|(a, b)| ts::ts_diff(a, b) as f32 / 90_000.0).unwrap_or(0.0)
            ));
            stats = Stats::default();
            stats_at = Instant::now();
        }

        // Sleep until the next unit is due (short, so commands and new data are seen)
        let wait = next_due.map(|d| d.saturating_duration_since(Instant::now())).unwrap_or(Duration::from_millis(5));
        let wait = wait.min(Duration::from_millis(5));
        if !wait.is_zero() {
            match cmds.recv_timeout(wait) {
                Ok(cmd) => pending.push_back(cmd),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// The live stream at master: the variant up to max_height, its segments from START_BACK behind the live edge,
/// each demuxed while it downloads; the playlist is read again every half target duration. Ends when stop is set
/// or the feeder drops its end of the channel.
fn fetch_live(net: &Net, cache: &Variants, master: &str, max_height: u32, stop: &AtomicBool, tx: &SyncSender<Msg>) -> Result<(), String> {
    let t0 = Instant::now();
    let known = cache.lock().unwrap().get(master).cloned();
    let chosen = match known {
        Some(v) => Some(v),
        None => {
            let list = hls::parse_master(&net.text(master)?, master);
            let v = hls::pick(&list, max_height).cloned();
            if let Some(v) = &v {
                cache.lock().unwrap().insert(master.to_string(), v.clone());
            }
            crate::log(&format!("fetch: master read in {} ms", t0.elapsed().as_millis()));
            v
        }
    };
    let (url, width, height, frame_rate) = match chosen {
        Some(v) => (v.url, v.width, v.height, v.frame_rate),
        // A media playlist given as the master
        None => (master.to_string(), 1920, 1080, 0.0),
    };
    tx.send(Msg::Variant { width, height, frame_rate }).map_err(|_| "stopped")?;
    let mut demux = Demux::new();
    let mut decoder = AacDecoder::new();
    let mut units = Vec::new();
    let mut last: Option<u64> = None;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let started = Instant::now();
        let media = hls::parse_media(&net.text(&url)?, &url);
        if last.is_none() {
            crate::log(&format!("fetch: media playlist at {} ms", t0.elapsed().as_millis()));
        }
        let fresh: Vec<&hls::Segment> = match last {
            None => media.segments.iter().skip(media.segments.len().saturating_sub(START_BACK)).collect(),
            Some(l) => media.segments.iter().filter(|s| s.seq > l).collect(),
        };
        let first_run = last.is_none();
        for seg in fresh {
            let mut body = net.reader(&seg.url)?;
            if first_run && last.is_none() {
                crate::log(&format!("fetch: first segment answering at {} ms", t0.elapsed().as_millis()));
            }
            loop {
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let n = body.read(&mut buf).map_err(|e| format!("{}: {e}", seg.url))?;
                if n == 0 {
                    break;
                }
                demux.push(&buf[..n], &mut units);
                for u in units.drain(..) {
                    send_unit(u, &mut decoder, tx)?;
                }
            }
            demux.flush(&mut units);
            for u in units.drain(..) {
                send_unit(u, &mut decoder, tx)?;
            }
            last = Some(seg.seq);
        }
        if media.ended {
            return Ok(());
        }
        // Read the playlist again after half a target duration
        let wait = Duration::from_secs_f64((media.target_duration / 2.0).max(1.0));
        while started.elapsed() < wait {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// A demuxed unit to the feeder: video as it is, audio decoded to PCM frame by frame
fn send_unit(u: Unit, decoder: &mut AacDecoder, tx: &SyncSender<Msg>) -> Result<(), String> {
    match u.kind {
        Kind::Video => tx.send(Msg::Unit(u)).map_err(|_| "stopped".to_string()),
        Kind::Audio => {
            let Some(pts) = u.pts else { return Ok(()) };
            for (i, (format, raw)) in aac::adts_frames(&u.data).into_iter().enumerate() {
                let ts = pts + (i as u64 * 1024 * 90_000) / format.rate() as u64;
                match decoder.decode(format, raw) {
                    Ok(pcm) => tx
                        .send(Msg::Pcm { ts, rate: format.rate(), pcm: pcm.to_vec() })
                        .map_err(|_| "stopped".to_string())?,
                    Err(e) => crate::log(&e),
                }
            }
            Ok(())
        }
    }
}
