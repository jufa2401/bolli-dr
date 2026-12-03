//! Live playback through the TV's own media server (com.webos.media, uMediaServer): the app hands it the HLS
//! address and the exported video window, and the system pipeline does download, demux, B-frame reordering,
//! A/V sync and presentation at the stream's rate (as the web app's <video> does, and ytnative). The variant is
//! chosen here (the best up to the asked height), so the picture starts at full quality instead of climbing.

use crate::hls;
use crate::luna::Luna;
use crate::net::Net;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub enum Cmd {
    Play { master: String, max_height: u32 },
    Stop,
    Quit,
}

#[derive(Clone, Default, Debug)]
pub struct Status {
    pub state: String,
    pub error: String,
    /// From the zap to the media server's play reply
    pub started_ms: Option<u64>,
    /// From the zap to the pipeline's first videoInfo (the decoder has the picture)
    pub picture_ms: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub frame_rate: f32,
}

pub struct Media {
    tx: Sender<Cmd>,
    pub status: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}

impl Media {
    pub fn spawn(app_id: String, window_id: String, net: Net) -> Media {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status { state: "starter".into(), ..Default::default() }));
        let st = status.clone();
        let thread = std::thread::Builder::new()
            .name("media".into())
            .spawn(move || run(app_id, window_id, net, rx, st))
            .expect("media thread");
        Media { tx, status, thread: Some(thread) }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Media {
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

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.to_string()).to_string()
}

const BUDGET: Duration = Duration::from_secs(8);

fn run(app_id: String, window_id: String, net: Net, cmds: Receiver<Cmd>, status: Arc<Mutex<Status>>) {
    let name = format!("com.webos.media.client.bollidr.{}", std::process::id());
    let luna = match Luna::new(Some(&name)) {
        Ok(l) => l,
        Err(e) => {
            crate::log(&format!("luna: {e}"));
            set(&status, |s| {
                s.state = "fejl".into();
                s.error = e;
            });
            return;
        }
    };
    crate::log(&format!("luna ready as {name}"));
    let mut media_id: Option<String> = None;
    let mut variants: HashMap<String, hls::Variant> = HashMap::new();
    let unload = |id: &str| {
        let r = luna.call("luna://com.webos.media/unload", &format!("{{\"mediaId\":{}}}", json_str(id)), BUDGET);
        crate::log(&format!("unload -> {}", r.unwrap_or_else(|e| e)));
    };
    let events: crate::luna::Events = Default::default();
    let mut sub: Option<std::ffi::c_ulong> = None;
    let mut zapped_at = Instant::now();
    // Loaded, waiting for the media server's loadCompleted before play (play earlier gives "Playing error")
    let mut awaiting_play: Option<String> = None;
    loop {
        // The media server's events, between commands
        luna.pump();
        let batch: Vec<String> = events.lock().unwrap().drain(..).collect();
        for e in batch {
            if e.contains("\"loadCompleted\"") {
                if let Some(id) = awaiting_play.take() {
                    let r = luna.call("luna://com.webos.media/play", &format!("{{\"mediaId\":{}}}", json_str(&id)), BUDGET);
                    let ms = zapped_at.elapsed().as_millis() as u64;
                    crate::log(&format!("loadCompleted, play ({ms} ms) -> {}", r.as_deref().unwrap_or("?")));
                    set(&status, |s| {
                        s.state = "spiller".into();
                        s.started_ms = Some(ms);
                    });
                }
            } else if e.contains("\"videoInfo\"") && status.lock().unwrap().picture_ms.is_none() {
                let ms = zapped_at.elapsed().as_millis() as u64;
                crate::log(&format!("picture after {ms} ms"));
                set(&status, |s| s.picture_ms = Some(ms));
            } else if e.contains("\"error\"") {
                crate::log(&format!("media event: {e}"));
                let text = serde_json::from_str::<serde_json::Value>(&e).ok()
                    .and_then(|v| v["error"]["errorText"].as_str().map(|s| s.to_string()))
                    .unwrap_or(e.clone());
                set(&status, |s| {
                    s.state = "fejl".into();
                    s.error = text;
                });
            } else if !e.contains("bufferRange") && !e.contains("currentTime") {
                crate::log(&format!("media event: {}", &e[..e.len().min(160)]));
            }
        }
        let cmd = match cmds.recv_timeout(Duration::from_millis(20)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // A burst of zaps: only the last one is played
        let mut cmd = cmd;
        while let Ok(next) = cmds.try_recv() {
            cmd = next;
        }
        match cmd {
            Cmd::Quit => break,
            Cmd::Stop => {
                if let Some(t) = sub.take() {
                    luna.cancel(t);
                }
                if let Some(id) = media_id.take() {
                    unload(&id);
                }
                set(&status, |s| s.state = "stoppet".into());
            }
            Cmd::Play { master, max_height } => {
                let t0 = Instant::now();
                zapped_at = t0;
                set(&status, |s| {
                    s.state = "indlæser".into();
                    s.error.clear();
                    s.started_ms = None;
                    s.picture_ms = None;
                });
                if let Some(t) = sub.take() {
                    luna.cancel(t);
                }
                awaiting_play = None;
                if let Some(id) = media_id.take() {
                    unload(&id);
                }
                events.lock().unwrap().clear();
                let variant = match variants.get(&master) {
                    Some(v) => Some(v.clone()),
                    None => net.text(&master).ok().and_then(|text| {
                        let list = hls::parse_master(&text, &master);
                        let v = hls::pick(&list, max_height).cloned();
                        if let Some(v) = &v {
                            variants.insert(master.clone(), v.clone());
                        }
                        v
                    }),
                };
                let (uri, w, h, fps) = match &variant {
                    Some(v) => (v.url.clone(), v.width, v.height, v.frame_rate),
                    None => (master.clone(), 0, 0, 0.0),
                };
                set(&status, |s| {
                    s.width = w;
                    s.height = h;
                    s.frame_rate = fps;
                });
                let load = format!(
                    "{{\"uri\":{},\"type\":\"media\",\"payload\":{{\"option\":{{\"appId\":{},\"windowId\":{},\"mediaTransportType\":\"HLS\",\"transmission\":{{\"contentsType\":\"LIVE\"}}}}}}}}",
                    json_str(&uri),
                    json_str(&app_id),
                    json_str(&window_id)
                );
                let reply = match luna.call("luna://com.webos.media/load", &load, BUDGET) {
                    Ok(r) => r,
                    Err(e) => {
                        crate::log(&format!("load: {e}"));
                        set(&status, |s| {
                            s.state = "fejl".into();
                            s.error = e;
                        });
                        continue;
                    }
                };
                crate::log(&format!("load ({} ms) -> {reply}", t0.elapsed().as_millis()));
                let v: serde_json::Value = serde_json::from_str(&reply).unwrap_or_default();
                let Some(id) = v["mediaId"].as_str().map(|s| s.to_string()) else {
                    set(&status, |s| {
                        s.state = "fejl".into();
                        s.error = format!("medieserveren afviste: {reply}");
                    });
                    continue;
                };
                match luna.subscribe("luna://com.webos.media/subscribe", &format!("{{\"mediaId\":{}}}", json_str(&id)), events.clone()) {
                    Ok(t) => sub = Some(t),
                    Err(e) => crate::log(&e),
                }
                awaiting_play = Some(id.clone());
                media_id = Some(id);
            }
        }
    }
    if let Some(id) = media_id.take() {
        unload(&id);
    }
}
