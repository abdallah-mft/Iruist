//! Connection hub: one phone, many desktop panels. Owns the shared state
//! (camera + view settings), routes media to the decoder / virtual mic, and
//! relays the encoded stream to desktop panels for preview.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use iruist_eptz::{Orientation, Viewport};
use iruist_transport::meter::{Ewma, RateMeter};
use serde_json::{Map, Value, json};
use tokio::sync::{broadcast, mpsc};

use crate::render::{View, parse_rotation};
use crate::video::{self, VideoIn};
use crate::audio;

#[derive(Clone, Debug)]
pub enum Out {
    Text(String),
    Bin(Bytes),
}

struct Phone {
    id: u64,
    tx: mpsc::UnboundedSender<Out>,
    link: &'static str,
    name: String,
}

struct Meters {
    frames: RateMeter,
    bits: RateMeter,
    latency: Ewma,
    last_video: Option<Instant>,
}

pub struct Hub {
    state: Mutex<Map<String, Value>>,
    caps: Mutex<Value>,
    codec: Mutex<Option<String>>,
    phone: Mutex<Option<Phone>>,
    phone_stats: Mutex<Value>,
    desks: broadcast::Sender<Out>,
    video_tx: std::sync::mpsc::Sender<VideoIn>,
    shared: Arc<video::Shared>,
    audio: Mutex<Option<audio::AudioOut>>,
    meters: Mutex<Meters>,
    t0: Instant,
    next_id: AtomicU64,
    /// Panel and bubble pages showing video right now (not minimized).
    viewers: AtomicUsize,
    /// The phone was told to idle at low frame rate because nobody watches.
    standby: AtomicBool,
    /// Since when nothing has watched the video (None = someone watches).
    unwatched_since: Mutex<Option<Instant>>,
    /// When the last keyframe request went to the phone (hub clock, us).
    last_kf_us: AtomicU64,
    /// Camera settings changed since they were last saved for the connected phone.
    settings_dirty: std::sync::atomic::AtomicBool,
    /// Wakes the audio thread to reopen the mic output.
    audio_cmd: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    data_dir: PathBuf,
    ips: Mutex<Vec<IpAddr>>,
    pub pairing: crate::pair::Pairing,
    /// Public-key fingerprint of our TLS certificate (the phone pins it).
    pub fp: Mutex<String>,
    out: (u32, u32),
}



/// Camera settings remembered per phone (by model name) in phones.json.
const CAMERA_KEYS: &[&str] = &[
    "deviceId", "width", "height", "fps", "bitrate", "codec", "ev", "aeLock", "iso", "shutter", "focus",
    "focusDistance", "wb", "kelvin", "flicker", "ois", "eis", "nr", "sharp", "fpsLock", "abr", "mic", "noise",
    "mirror", "flip", "rot", "upright", "autoframe",
];

/// "Reset picture settings": exposure, focus, white balance, image, framing and
/// orientation back to their defaults. Lens, resolution, bitrate and mic stay.
fn reset_picture() -> Map<String, Value> {
    const KEYS: &[&str] = &[
        "ev", "aeLock", "iso", "shutter", "focus", "focusDistance", "wb", "kelvin", "flicker", "ois", "eis", "nr",
        "sharp", "fpsLock", "abr", "mirror", "flip", "rot", "upright", "autoframe", "ez", "cx", "cy", "torch",
    ];
    let d = default_state();
    KEYS.iter().filter_map(|k| d.get(*k).map(|v| (k.to_string(), v.clone()))).collect()
}

fn default_state() -> Map<String, Value> {
    let v = json!({
        "ez": 1.0, "cx": 0.5, "cy": 0.5, "mirror": false, "flip": false, "rot": 0, "upright": true, "grid": false,
        "deviceId": null, "codec": "h264", "width": 1920, "height": 1080, "fps": 30, "bitrate": 8000,
        "zoom": null, "torch": false, "ev": 0, "aeLock": false, "iso": 0, "shutter": 0,
        "focus": "auto", "focusDistance": null, "wb": "auto", "kelvin": 5000,
        "fpsLock": true, "autoframe": false, "abr": true,
        "flicker": "auto", "ois": true, "eis": false, "nr": "fast", "sharp": "fast",
        "mic": true, "noise": true, "stealth": false, "presets": [], "profiles": [], "micOut": "",
        "look": "none", "bg": "off", "bgImage": false
    });
    match v {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

impl Hub {
    pub fn start(out: (u32, u32), data_dir: PathBuf, ips: Vec<IpAddr>) -> Arc<Self> {
        let shared = Arc::new(video::Shared {
            view: Mutex::new(View::default()),
            stats: Default::default(),
            want_keyframe: Default::default(),
            queued: Default::default(),
            vcam_active: Default::default(),
            effects: Mutex::new(crate::effects::Settings {
                image: std::fs::read(data_dir.join("background.bin")).ok().and_then(|b| crate::effects::Picture::from_bytes(&b)).map(Arc::new),
                ..Default::default()
            }),
        });
        let (video_tx, video_rx) = std::sync::mpsc::channel();
        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("decode".into())
                .spawn(move || video::run(video_rx, shared, out.0, out.1))
                .expect("spawn decode thread");
        }
        let mut state = default_state();
        for key in ["presets", "profiles", "micOut", "look", "bg"] {
            if let Ok(s) = std::fs::read_to_string(data_dir.join(format!("{key}.json"))) {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    state.insert(key.into(), v);
                }
            }
        }
        state.insert("bgImage".into(), json!(shared.effects.lock().unwrap().image.is_some()));
        let (desks, _) = broadcast::channel(512);
        let pairing = crate::pair::Pairing::load(data_dir.join("paired.json"));
        let hub = Arc::new(Self {
            pairing,
            fp: Mutex::new(String::new()),
            state: Mutex::new(state),
            caps: Mutex::new(Value::Null),
            codec: Mutex::new(None),
            phone: Mutex::new(None),
            phone_stats: Mutex::new(Value::Null),
            desks,
            video_tx,
            shared,
            audio: Mutex::new(None),
            meters: Mutex::new(Meters {
                frames: RateMeter::new(Duration::from_secs(1)),
                bits: RateMeter::new(Duration::from_secs(1)),
                latency: Ewma::default(),
                last_video: None,
            }),
            t0: Instant::now(),
            next_id: AtomicU64::new(1),
            viewers: AtomicUsize::new(0),
            standby: AtomicBool::new(false),
            unwatched_since: Mutex::new(None),
            last_kf_us: AtomicU64::new(0),
            settings_dirty: Default::default(),
            audio_cmd: Mutex::new(None),
            data_dir,
            ips: Mutex::new(ips),
            out,
        });
        hub.update_view();
        // cpal streams are not Send on every backend: keep it on its own thread.
        {
            let hub = hub.clone();
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            *hub.audio_cmd.lock().unwrap() = Some(tx);
            std::thread::spawn(move || {
                // Reopens when the chosen output changes, and retries every 10 s while none is
                // found (VB-Cable installed while the app runs).
                let mut warned = false;
                loop {
                    let pick = hub.state.lock().unwrap().get("micOut").and_then(Value::as_str).unwrap_or("").to_string();
                    let needles: Vec<&str> = if pick.is_empty() { vec!["CABLE Input", "VB-Audio Virtual Cable", "Iruist"] } else { vec![pick.as_str()] };
                    let handle = match audio::open(&needles) {
                        Ok(h) => {
                            tracing::info!("virtual mic plays into {}", h.out.device);
                            *hub.audio.lock().unwrap() = Some(h.out.clone());
                            warned = false;
                            Some(h)
                        }
                        Err(e) => {
                            if !warned {
                                tracing::warn!("virtual mic disabled: {e:#}. Outputs: {:?}", audio::find_device_names());
                                warned = true;
                            }
                            *hub.audio.lock().unwrap() = None;
                            None
                        }
                    };
                    let wait = if handle.is_some() { std::time::Duration::from_secs(3600 * 24) } else { std::time::Duration::from_secs(10) };
                    match rx.recv_timeout(wait) {
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                        _ => {}
                    }
                    *hub.audio.lock().unwrap() = None;
                    drop(handle);
                }
            });
        }
        tokio::spawn(stats_loop(hub.clone()));
        tokio::spawn(update_loop(hub.clone()));
        hub
    }

    fn now_us(&self) -> u64 {
        self.t0.elapsed().as_micros() as u64
    }

    fn state_msg(&self) -> String {
        json!({"t": "state", "v": Value::Object(self.state.lock().unwrap().clone())}).to_string()
    }

    fn to_phone(&self, o: Out) {
        if let Some(p) = &*self.phone.lock().unwrap() {
            let _ = p.tx.send(o);
        }
    }

    fn to_all(&self, s: String) {
        let _ = self.desks.send(Out::Text(s.clone()));
        self.to_phone(Out::Text(s));
    }

    /// Ask the phone for a keyframe, at most one per 800 ms. Requests in between are
    /// merged into one sent later by `stats_loop`: a burst of requests (a slow or hidden
    /// window) would otherwise make the phone send keyframe after keyframe and stutter.
    fn request_keyframe(&self) {
        let now = self.now_us();
        let last = self.last_kf_us.load(Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) < 800_000 {
            self.shared.want_keyframe.store(true, Ordering::Relaxed);
            return;
        }
        self.last_kf_us.store(now.max(1), Ordering::Relaxed);
        self.to_phone(Out::Text(r#"{"t":"kf"}"#.into()));
    }

    fn update_view(&self) {
        let st = self.state.lock().unwrap();
        let f = |k: &str, d: f64| st.get(k).and_then(Value::as_f64).unwrap_or(d) as f32;
        let b = |k: &str| st.get(k).and_then(Value::as_bool).unwrap_or(false);
        let view = View {
            viewport: Viewport { zoom: f("ez", 1.0), cx: f("cx", 0.5), cy: f("cy", 0.5) }.clamped(),
            orientation: Orientation {
                rotation: parse_rotation(st.get("rot").and_then(Value::as_i64).unwrap_or(0)),
                mirror: b("mirror"),
                flip: b("flip"),
            },
        };
        *self.shared.view.lock().unwrap() = view;
        let s = |k: &str| st.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let mut fx = self.shared.effects.lock().unwrap();
        fx.look = crate::effects::Look::parse(&s("look"));
        fx.bg = crate::effects::Background::parse(&s("bg"));
    }

    fn apply_set(&self, v: Map<String, Value>) {
        let presets_changed = v.contains_key("presets");
        let profiles_changed = v.contains_key("profiles");
        let mic_out_changed = v.contains_key("micOut");
        let v_keys: Vec<String> = v.keys().cloned().collect();
        if v.keys().any(|k| CAMERA_KEYS.contains(&k.as_str())) {
            self.settings_dirty.store(true, Ordering::Relaxed);
        }
        {
            let mut st = self.state.lock().unwrap();
            for (k, val) in v {
                // Only known keys; ignore anything else.
                if st.contains_key(&k) {
                    st.insert(k, val);
                }
            }
            // Clamp the viewport so every client sees the same legal value.
            let f = |k: &str, d: f64| st.get(k).and_then(Value::as_f64).unwrap_or(d) as f32;
            let vp = Viewport { zoom: f("ez", 1.0), cx: f("cx", 0.5), cy: f("cy", 0.5) }.clamped();
            st.insert("ez".into(), json!(vp.zoom));
            st.insert("cx".into(), json!(vp.cx));
            st.insert("cy".into(), json!(vp.cy));
            if presets_changed {
                if let Some(p) = st.get("presets") {
                    let _ = std::fs::write(self.data_dir.join("presets.json"), p.to_string());
                }
            }
            if mic_out_changed {
                if let Some(p) = st.get("micOut") {
                    let _ = std::fs::write(self.data_dir.join("micOut.json"), p.to_string());
                }
            }
            for key in ["look", "bg"] {
                if v_keys.iter().any(|k| k == key) {
                    if let Some(p) = st.get(key) {
                        let _ = std::fs::write(self.data_dir.join(format!("{key}.json")), p.to_string());
                    }
                }
            }
            if profiles_changed {
                if let Some(p) = st.get("profiles") {
                    let _ = std::fs::write(self.data_dir.join("profiles.json"), p.to_string());
                }
            }
        }
        self.update_view();
        self.to_all(self.state_msg());
        if mic_out_changed {
            if let Some(tx) = &*self.audio_cmd.lock().unwrap() {
                let _ = tx.send(());
            }
        }
    }

    fn phones_file(&self) -> PathBuf {
        self.data_dir.join("phones.json")
    }

    /// The connected phone's settings to disk (called from the stats loop when they changed).
    fn save_phone_settings(&self) {
        let Some(name) = self.phone.lock().unwrap().as_ref().map(|p| p.name.clone()) else { return };
        let mut all: Map<String, Value> = std::fs::read(self.phones_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let st = self.state.lock().unwrap();
        let mine: Map<String, Value> =
            CAMERA_KEYS.iter().filter_map(|k| st.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
        drop(st);
        all.insert(name, Value::Object(mine));
        let _ = std::fs::write(self.phones_file(), Value::Object(all).to_string());
    }

    /// Once a second. With no app on the Iruist Camera and no panel or bubble showing video
    /// for 20 s, the phone idles at a low frame rate and bitrate (less heat and battery).
    /// It is back to full quality as soon as anything watches again.
    pub fn standby_tick(&self) {
        if self.phone.lock().unwrap().is_none() {
            return;
        }
        let watched = self.viewers.load(Ordering::Relaxed) > 0 || self.shared.vcam_active.load(Ordering::Relaxed);
        let mut since = self.unwatched_since.lock().unwrap();
        if watched {
            *since = None;
            if self.standby.swap(false, Ordering::Relaxed) {
                tracing::info!("standby: off, something watches the camera");
                self.to_phone(Out::Text(r#"{"t":"standby","v":false}"#.into()));
                self.request_keyframe();
            }
            return;
        }
        let at = *since.get_or_insert_with(Instant::now);
        if at.elapsed() >= std::time::Duration::from_secs(20) && !self.standby.swap(true, Ordering::Relaxed) {
            tracing::info!("standby: on, nothing has watched the camera for 20 s");
            self.to_phone(Out::Text(r#"{"t":"standby","v":true}"#.into()));
        }
    }

    /// A phone connected: bring back what it used last time.
    fn restore_phone_settings(&self, name: &str) {
        let saved = std::fs::read(self.phones_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<Map<String, Value>>(&b).ok())
            .and_then(|mut all| all.remove(name));
        if let Some(Value::Object(v)) = saved {
            tracing::info!("restoring saved settings for {name}");
            self.apply_set(v);
            self.settings_dirty.store(false, Ordering::Relaxed);
        }
    }

    /// Auto-framing: keep the face a bit above center at ~28% of the picture height.
    /// Small moves are ignored so the view holds still; the renderer eases between targets.
    fn auto_frame(&self, face: Option<&Value>) {
        let on = self.state.lock().unwrap().get("autoframe").and_then(Value::as_bool).unwrap_or(false);
        if !on {
            return;
        }
        let Some(f) = face.and_then(Value::as_array) else { return };
        let g = |i: usize| f.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        let (fx, fy, fh) = (g(0), g(1), g(3));
        if fh <= 0.01 {
            return;
        }
        let ez = (0.28 / fh).clamp(1.0, 3.0);
        let cx = fx;
        let cy = fy + 0.08 / ez;
        let vp = Viewport { zoom: ez as f32, cx: cx as f32, cy: cy as f32 }.clamped();
        let cur = {
            let st = self.state.lock().unwrap();
            let f = |k: &str, d: f64| st.get(k).and_then(Value::as_f64).unwrap_or(d);
            (f("ez", 1.0), f("cx", 0.5), f("cy", 0.5))
        };
        let moved = ((vp.cx as f64 - cur.1).abs() > 0.04 / cur.0)
            || ((vp.cy as f64 - cur.2).abs() > 0.04 / cur.0)
            || ((vp.zoom as f64 / cur.0).ln().abs() > 0.12);
        if moved {
            let mut v = Map::new();
            v.insert("ez".into(), json!(vp.zoom));
            v.insert("cx".into(), json!(vp.cx));
            v.insert("cy".into(), json!(vp.cy));
            self.apply_set(v);
        }
    }

    /// The PC's LAN addresses changed (sleep, other Wi-Fi): update links and the QR code.
    pub fn set_ips(&self, ips: Vec<IpAddr>) {
        let mut cur = self.ips.lock().unwrap();
        if *cur == ips {
            return;
        }
        tracing::info!("network changed: {:?}", ips);
        *cur = ips;
        drop(cur);
        self.send_info();
    }

    /// Push `info` (addresses, pairing code, outputs) to every open panel.
    pub fn send_info(&self) {
        let _ = self.desks.send(Out::Text(json!({"t": "info", "v": self.info()}).to_string()));
    }

    /// Link for the phone app's Scan button and the phone camera: where this PC is, its TLS key
    /// (so the phone pins the right PC from the first contact) and the one-time pairing code.
    /// A new background picture from the panel (empty: remove it).
    fn set_background(&self, b: &[u8]) {
        let path = self.data_dir.join("background.bin");
        let pic = crate::effects::Picture::from_bytes(b).map(Arc::new);
        match &pic {
            Some(p) => {
                let _ = std::fs::write(&path, p.to_bytes());
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
        let has = pic.is_some();
        self.shared.effects.lock().unwrap().image = pic;
        let mut m = Map::new();
        m.insert("bgImage".into(), json!(has));
        let bg_is_image = self.state.lock().unwrap().get("bg").and_then(Value::as_str) == Some("image");
        if has {
            m.insert("bg".into(), json!("image"));
        } else if bg_is_image {
            m.insert("bg".into(), json!("off"));
        }
        // Internal key: set directly (apply_set accepts it since it is in the state).
        self.apply_set(m);
    }

    pub fn pair_link(&self) -> String {
        let ips: Vec<String> = self.ips.lock().unwrap().iter().map(|ip| ip.to_string()).collect();
        let name = pc_name();
        format!(
            "iruist://pair?n={}&h={}&p={}&fp={}&c={}",
            crate::report::encode(&name),
            ips.join(","),
            crate::APP_TLS_PORT,
            self.fp.lock().unwrap(),
            self.pairing.code(),
        )
    }

    fn info(&self) -> Value {
        let fw = crate::firewall::last();
        json!({
            "out": [self.out.0, self.out.1],
            "audio": self.audio.lock().unwrap().as_ref().map(|a| a.device.clone()),
            "outputs": audio::find_device_names(),
            "vcam": self.shared.stats.lock().unwrap().vcam,
            "camReady": crate::vcam::camera_registered(),
            "firewall": { "blocked": fw.blocked, "public": fw.public },
            "ips": self.ips.lock().unwrap().iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
            "version": env!("CARGO_PKG_VERSION"),
            "update": crate::update::info(),
            "updateCheck": crate::update::last_check(),
            "pair": {
                "code": self.pairing.code(),
                "required": self.pairing.required(),
                "count": self.pairing.count(),
            },
        })
    }
}

/// Look for a newer release shortly after start, then twice a day.
/// IRUIST_NO_UPDATE_CHECK=1 turns it off.
async fn update_loop(hub: Arc<Hub>) {
    if std::env::var_os("IRUIST_NO_UPDATE_CHECK").is_some() {
        return;
    }
    tokio::time::sleep(Duration::from_secs(20)).await;
    loop {
        if tokio::task::spawn_blocking(crate::update::check).await.unwrap_or(false) {
            hub.send_info();
        }
        tokio::time::sleep(Duration::from_secs(12 * 3600)).await;
    }
}

async fn stats_loop(hub: Arc<Hub>) {
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        tick.tick().await;
        if hub.shared.want_keyframe.swap(false, Ordering::Relaxed) {
            hub.request_keyframe();
        }
        if hub.settings_dirty.swap(false, Ordering::Relaxed) {
            hub.save_phone_settings();
        }
        let now = Instant::now();
        let (fps, kbps, lat, stale) = {
            let mut m = hub.meters.lock().unwrap();
            (
                m.frames.count_rate(now),
                m.bits.rate(now) / 1000.0,
                m.latency.get().unwrap_or(0.0),
                m.last_video.is_none_or(|t| now.duration_since(t) > Duration::from_secs(2)),
            )
        };
        let mut d = *hub.shared.stats.lock().unwrap();
        if !hub.shared.vcam_active.load(Ordering::Relaxed) {
            // Not decoding on the PC: report the size the phone was asked to send.
            let st = hub.state.lock().unwrap();
            d.width = st.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
            d.height = st.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
            d.render_ms = 0.0;
        }
        let (link, name) = match &*hub.phone.lock().unwrap() {
            Some(p) => (Some(p.link), Some(p.name.clone())),
            None => (None, None),
        };
        let audio = hub.audio.lock().unwrap().as_ref().map(|a| (a.device.clone(), a.buffered_ms()));
        let v = json!({
            "t": "stats",
            "v": {
                "connected": link.is_some(),
                "link": link, "phone": name,
                "streaming": !stale,
                "width": d.width, "height": d.height,
                "fps": (fps * 10.0).round() / 10.0,
                "kbps": kbps.round(),
                // capture -> received on desktop, plus decode + render.
                "latency": ((lat / 1000.0) as f32 + d.decode_ms + d.render_ms).round(),
                "net_ms": (lat / 1000.0).round(),
                "decode_ms": (d.decode_ms * 10.0).round() / 10.0,
                "render_ms": (d.render_ms * 10.0).round() / 10.0,
                "vcam": d.vcam, "vcam_in_use": d.vcam_in_use,
                "out": [hub.out.0, hub.out.1],
                "audio": audio.as_ref().map(|a| &a.0),
                "audio_ms": audio.map(|a| a.1.round()),
                "errors": d.errors,
                "phone_stats": hub.phone_stats.lock().unwrap().clone(),
            }
        });
        hub.to_all(v.to_string());
    }
}

pub fn router(hub: Arc<Hub>) -> Router {
    macro_rules! asset {
        ($path:literal, $ty:literal) => {
            get(|| async { ([(header::CONTENT_TYPE, $ty), (header::CACHE_CONTROL, "no-cache")], include_str!($path)) })
        };
    }
    macro_rules! static_bytes {
        ($path:literal, $ty:literal) => {
            get(|| async { ([(header::CONTENT_TYPE, $ty), (header::CACHE_CONTROL, "max-age=86400")], &include_bytes!($path)[..]) })
        };
    }
    Router::new()
        .route("/desk", get(desk_page))
        .route("/bubble", get(bubble_page))
        .route("/bubble.js", asset!("../web/bubble.js", "text/javascript"))
        .route("/app.css", asset!("../web/app.css", "text/css"))
        .route("/controls.js", asset!("../web/controls.js", "text/javascript"))
        .route("/desk.js", asset!("../web/desk.js", "text/javascript"))
        .route("/i18n.js", asset!("../web/i18n.js", "text/javascript"))
        .route("/lang/{file}", get(lang_file))
        .route("/fonts/kalam-bold.ttf", static_bytes!("../web/fonts/kalam-bold.ttf", "font/ttf"))
        .route("/fonts/jetbrains-mono.ttf", static_bytes!("../web/fonts/jetbrains-mono.ttf", "font/ttf"))
        .route("/logo.png", static_bytes!("../web/logo.png", "image/png"))
        .route("/info", get(info_page))
        .route("/qr.svg", get(qr_svg))
        .route("/ws", get(ws_handler))
        .layer(axum::middleware::map_response(security_headers))
        .with_state(hub)
}

/// Host part of a Host or Origin value: "http://localhost:47821" or "127.0.0.1:47821" -> host.
fn host_of(v: &str) -> &str {
    let v = v.split_once("://").map_or(v, |(_, rest)| rest);
    let v = v.split('/').next().unwrap_or("");
    if let Some(rest) = v.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    v.rsplit_once(':').map_or(v, |(h, _)| h)
}

fn is_local_name(h: &str) -> bool {
    matches!(h.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

/// A request we trust as coming from this PC: loopback socket, addressed to a loopback name
/// (stops DNS rebinding), and not started by some other website open in a browser.
fn local_request(addr: &SocketAddr, headers: &HeaderMap) -> bool {
    let host_ok = headers.get(header::HOST).and_then(|v| v.to_str().ok()).is_none_or(|h| is_local_name(host_of(h)));
    let origin_ok = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).is_none_or(|o| is_local_name(host_of(o)));
    addr.ip().is_loopback() && host_ok && origin_ok
}

/// No framing (clickjacking) and no type sniffing on anything we serve.
async fn security_headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("frame-ancestors 'none'"));
    r
}

/// Addresses, device names and the pairing code: this PC only.
async fn info_page(ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, State(h): State<Arc<Hub>>) -> Response {
    if !local_request(&addr, &headers) {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    axum::Json(h.info()).into_response()
}

/// Translations (i18n/lang in the repository, shared with the phone app).
async fn lang_file(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    macro_rules! langs {
        ($($c:literal),*) => {
            match file.as_str() {
                $(concat!($c, ".json") => include_str!(concat!("../../../i18n/lang/", $c, ".json")),)*
                _ => return axum::http::StatusCode::NOT_FOUND.into_response(),
            }
        };
    }
    let body = langs!("ar", "bn", "de", "es", "fa", "fr", "hi", "id", "it", "ja", "ko", "pl", "pt", "ru", "th", "tr", "ur", "vi", "zh");
    ([(header::CONTENT_TYPE, "application/json; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}

async fn desk_page(ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if !local_request(&addr, &headers) {
        return (axum::http::StatusCode::FORBIDDEN, "The Iruist panel only opens on the PC running Iruist").into_response();
    }
    // The page reads the OS from <html data-os>, for the few labels that differ.
    const HTML: &str = if cfg!(windows) { "<html data-os=\"windows\" " } else { "<html data-os=\"linux\" " };
    let page = include_str!("../web/desk.html").replacen("<html ", HTML, 1);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], page).into_response()
}

async fn bubble_page(ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    if !local_request(&addr, &headers) {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], include_str!("../web/bubble.html"))
        .into_response()
}

/// Plain-WebSocket endpoint for the native phone app (LAN + USB tunnel).
/// The name phones show and pair under: the same in mDNS, the QR code and /who.
pub fn pc_name() -> String {
    hostname::get().ok().and_then(|h| h.into_string().ok()).unwrap_or_else(|| "iruist-pc".into())
}

pub fn phone_router(hub: Arc<Hub>) -> Router {
    Router::new()
        .route("/ws", get(ws_handler))
        .route("/hello", get(|| async { concat!("iruist ", env!("CARGO_PKG_VERSION")) }))
        // What mDNS would have said, for phones that found this PC by scanning the network
        // because the router drops multicast. The key fingerprint is public, as in mDNS.
        .route(
            "/who",
            get(|State(hub): State<Arc<Hub>>| async move {
                axum::Json(json!({ "name": pc_name(), "v": env!("CARGO_PKG_VERSION"), "fp": *hub.fp.lock().unwrap() }))
            }),
        )
        .layer(axum::middleware::map_response(security_headers))
        .with_state(hub)
}

async fn qr_svg(ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, State(hub): State<Arc<Hub>>) -> Response {
    // Carries the pairing code: this PC only.
    if !local_request(&addr, &headers) {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    let url = hub.pair_link();
    let svg = qrcode::QrCode::with_error_correction_level(url.as_bytes(), qrcode::EcLevel::M)
        .map(|c| qr_sketch(&c))
        .unwrap_or_default();
    ([(header::CONTENT_TYPE, "image/svg+xml")], svg).into_response()
}

/// The pairing QR in the app's style: soft rounded modules in ink on cream, with the three
/// corner eyes drawn as rounded squares in the accent color. Always dark on light, which
/// every scanner reads, in both themes.
fn qr_sketch(code: &qrcode::QrCode) -> String {
    use std::fmt::Write;
    let n = code.width();
    let colors = code.to_colors();
    let dark = |x: usize, y: usize| x < n && y < n && colors[y * n + x] == qrcode::Color::Dark;
    let eye = |x: usize, y: usize| (x < 7 && y < 7) || (x >= n - 7 && y < 7) || (x < 7 && y >= n - 7);
    let q = 2.0; // quiet zone in modules; the page adds padding around it
    let size = n as f64 + 2.0 * q;
    let mut d = String::new();
    for y in 0..n {
        for x in 0..n {
            if !dark(x, y) || eye(x, y) {
                continue;
            }
            // Neighbors joined into one shape read as a pen line instead of loose dots.
            let (px, py) = (x as f64 + q, y as f64 + q);
            let r = 0.3;
            let side = 1.0 - 2.0 * r;
            let _ = write!(d, "M{:.2} {py}h{side:.2}a{r} {r} 0 0 1 {r} {r}v{side:.2}a{r} {r} 0 0 1 -{r} {r}h-{side:.2}a{r} {r} 0 0 1 -{r} -{r}v-{side:.2}a{r} {r} 0 0 1 {r} -{r}z", px + r);
            if dark(x + 1, y) && !eye(x + 1, y) {
                let _ = write!(d, "M{:.2} {py}h1v1h-1z", px + 0.5);
            }
            if dark(x, y + 1) && !eye(x, y + 1) {
                let _ = write!(d, "M{px} {:.2}h1v1h-1z", py + 0.5);
            }
        }
    }
    let mut eyes = String::new();
    for (ex, ey) in [(0usize, 0usize), (n - 7, 0), (0, n - 7)] {
        let (x, y) = (ex as f64 + q, ey as f64 + q);
        let _ = write!(
            eyes,
            r##"<rect x="{:.2}" y="{:.2}" width="6" height="6" rx="1.4" fill="none" stroke="#4A3DB5" stroke-width="1"/><rect x="{:.2}" y="{:.2}" width="3" height="3" rx="0.7" fill="#1E1B2E"/>"##,
            x + 0.5, y + 0.5, x + 2.0, y + 2.0
        );
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" width="240" height="240" shape-rendering="geometricPrecision"><rect width="{size}" height="{size}" fill="#FFFDF7"/><path d="{d}" fill="#1E1B2E"/>{eyes}</svg>"##
    )
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<HashMap<String, String>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(hub): State<Arc<Hub>>,
) -> Response {
    let ws = ws.max_message_size(16 << 20).max_frame_size(16 << 20);
    // Loopback is only trusted when it is really this PC, not a web page in a browser
    // reaching 127.0.0.1 (cross-site WebSocket) or a rebinding DNS name.
    let local = local_request(&addr, &headers);
    match q.get("role").map(String::as_str) {
        Some("phone") => {
            let name: String = q.get("name").cloned().unwrap_or_else(|| "Phone".into()).chars().take(40).collect();
            // USB (adb tunnel) arrives on loopback and is trusted; Wi-Fi must be paired.
            let verdict = if local {
                crate::pair::Verdict::Ok
            } else if addr.ip().is_loopback() {
                tracing::warn!("refused a loopback phone connection from a web page (origin {:?})", headers.get(header::ORIGIN));
                return axum::http::StatusCode::FORBIDDEN.into_response();
            } else {
                hub.pairing.check(&name, q.get("token").map(String::as_str), q.get("code").map(String::as_str))
            };
            match verdict {
                crate::pair::Verdict::Ok => ws.on_upgrade(move |s| phone_session(hub, s, addr, name, None)),
                crate::pair::Verdict::Paired(token) => {
                    hub.send_info();
                    ws.on_upgrade(move |s| phone_session(hub, s, addr, name, Some(token)))
                }
                crate::pair::Verdict::NeedCode { bad, locked } => {
                    if bad {
                        tracing::warn!("pairing: wrong code from {name} ({addr})");
                        hub.send_info();
                    }
                    // Upgrade, say why, close: browsers cannot read an HTTP error on a WebSocket.
                    ws.on_upgrade(move |mut s| async move {
                        let m = json!({"t": "need_code", "bad": bad, "locked": locked}).to_string();
                        let _ = s.send(Message::Text(m.into())).await;
                        let _ = s.send(Message::Close(None)).await;
                    })
                }
            }
        }
        // The control panel sees the camera: only this PC may open it.
        _ if local => ws.on_upgrade(move |s| desk_session(hub, s)),
        _ => axum::http::StatusCode::FORBIDDEN.into_response(),
    }
}

fn parse_obj(t: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(t) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

/// Handle a text message common to phone and desk. Returns a direct reply.
fn handle_common(hub: &Hub, m: &Map<String, Value>) -> Option<String> {
    match m.get("t").and_then(Value::as_str)? {
        "set" => {
            if let Some(Value::Object(v)) = m.get("v") {
                if v.get("reset").and_then(Value::as_bool) == Some(true) {
                    hub.apply_set(reset_picture());
                } else {
                    let mut v = v.clone();
                    // Only the PC knows whether it has a background picture.
                    v.remove("bgImage");
                    hub.apply_set(v);
                }
            }
            None
        }
        "ping" => Some(json!({"t": "pong", "c": m.get("c"), "s": hub.now_us()}).to_string()),
        "kf" => {
            hub.request_keyframe();
            None
        }
        // Desk click on the preview: focus/expose there (frame coords), forwarded to the phone.
        "tap" => {
            let x = m.get("x").and_then(Value::as_f64).unwrap_or(-1.0);
            let y = m.get("y").and_then(Value::as_f64).unwrap_or(-1.0);
            hub.to_phone(Out::Text(json!({"t": "tap", "x": x, "y": y}).to_string()));
            let _ = hub.desks.send(Out::Text(json!({"t": "tap", "x": x, "y": y}).to_string()));
            None
        }
        // The phone app crashed last time: keep its report in our log.
        "crash" => {
            let report: String = m.get("v").and_then(serde_json::Value::as_str).unwrap_or("").chars().take(16_000).collect();
            tracing::error!("phone app crash report:\n{report}");
            None
        }
        // The phone's own record of links it lost, so the PC log (and its bug report) has both sides.
        "drops" => {
            for d in m.get("v").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(20) {
                let d: String = d.chars().take(300).collect();
                tracing::warn!("phone says it lost the link at {d}");
            }
            None
        }
        // Largest face from the phone's detector: auto-framing moves the digital camera to it.
        "face" => {
            hub.auto_frame(m.get("v"));
            None
        }
        // Desk "Disconnect": the phone stops and closes its link, which ends its session.
        "bye" => {
            hub.to_phone(Out::Text(r#"{"t":"bye"}"#.into()));
            None
        }
        _ => None,
    }
}

async fn phone_session(hub: Arc<Hub>, socket: WebSocket, addr: SocketAddr, name: String, token: Option<String>) {
    let id = hub.next_id.fetch_add(1, Ordering::Relaxed);
    let link = if addr.ip().is_loopback() { "USB" } else { "Wi-Fi" };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let old = hub.phone.lock().unwrap().replace(Phone { id, tx, link, name: name.clone() });
    drop(old); // previous phone's session ends when its channel closes
    tracing::info!("phone connected: {name} via {link} ({addr})");
    // A new connection starts at full quality, with 20 s for a window or app to look.
    hub.standby.store(false, Ordering::Relaxed);
    *hub.unwatched_since.lock().unwrap() = None;
    hub.restore_phone_settings(&name);
    let (mut sink, mut stream) = socket.split();
    if let Some(token) = token {
        let fp = hub.fp.lock().unwrap().clone();
        let _ = sink.send(Message::Text(json!({"t": "paired", "token": token, "fp": fp}).to_string().into())).await;
    }
    let _ = sink.send(Message::Text(hub.state_msg().into())).await;
    let _ = hub.desks.send(Out::Text(json!({"t": "phone", "connected": true, "link": link}).to_string()));

    // Why the session ended, for the log: dropped links are otherwise impossible to tell apart.
    let why: String;
    loop {
        tokio::select! {
            out = rx.recv() => {
                let Some(out) = out else { why = "replaced by a newer connection".into(); break };
                let msg = match out {
                    Out::Text(s) => Message::Text(s.into()),
                    Out::Bin(b) => Message::Binary(b),
                };
                if let Err(e) = sink.send(msg).await { why = format!("send failed: {e}"); break; }
            }
            msg = stream.next() => {
                let msg = match msg {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => { why = format!("read failed: {e}"); break }
                    None => { why = "the phone closed the connection without a close message".into(); break }
                };
                match msg {
                    Message::Binary(b) => on_phone_binary(&hub, b),
                    Message::Text(t) => {
                        let Some(m) = parse_obj(&t) else { continue };
                        match m.get("t").and_then(Value::as_str) {
                            Some("caps") => {
                                *hub.caps.lock().unwrap() = m.get("v").cloned().unwrap_or(Value::Null);
                                let _ = hub.desks.send(Out::Text(t.to_string()));
                            }
                            Some("codec") => {
                                *hub.codec.lock().unwrap() = m.get("v").and_then(Value::as_str).map(String::from);
                                let _ = hub.desks.send(Out::Text(t.to_string()));
                            }
                            Some("pstats") => {
                                *hub.phone_stats.lock().unwrap() = m.get("v").cloned().unwrap_or(Value::Null);
                            }
                            _ => {
                                if let Some(r) = handle_common(&hub, &m) {
                                    if let Err(e) = sink.send(Message::Text(r.into())).await { why = format!("send failed: {e}"); break; }
                                }
                            }
                        }
                    }
                    Message::Close(f) => {
                        why = match f {
                            Some(f) => format!("the phone closed it ({} {})", u16::from(f.code), f.reason),
                            None => "the phone closed it".into(),
                        };
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    let mut p = hub.phone.lock().unwrap();
    if p.as_ref().is_some_and(|p| p.id == id) {
        *p = None;
        let _ = hub.desks.send(Out::Text(json!({"t": "phone", "connected": false}).to_string()));
        tracing::info!("phone disconnected: {name}: {why}");
    } else {
        tracing::info!("earlier link from {name} ended: {why}");
    }
}

/// Binary frames from the phone:
/// video `[1][flags][ts_us:u64 BE][annexb]`, audio `[2][rate:u32 BE][ts_us:u64 BE][s16le mono]`.
fn on_phone_binary(hub: &Hub, b: Bytes) {
    let now = Instant::now();
    match b.first() {
        Some(1) if b.len() > 10 => {
            let key = b[1] & 1 != 0;
            let ts = u64::from_be_bytes(b[2..10].try_into().unwrap());
            {
                let mut m = hub.meters.lock().unwrap();
                m.frames.record(now, 1);
                m.bits.record(now, b.len() as u64 * 8);
                m.last_video = Some(now);
                let rx = hub.now_us();
                if ts > 0 && ts <= rx + 1_000_000 {
                    let lat = rx.saturating_sub(ts) as f64;
                    m.latency.update(lat, 0.1);
                }
            }
            hub.shared.queued.fetch_add(1, Ordering::Relaxed);
            let _ = hub.video_tx.send(VideoIn { keyframe: key, data: b.slice(10..) });
            let _ = hub.desks.send(Out::Bin(b));
        }
        Some(2) if b.len() > 13 => {
            let rate = u32::from_be_bytes(b[1..5].try_into().unwrap());
            if let Some(a) = &*hub.audio.lock().unwrap() {
                a.push(&b[13..], rate);
            }
        }
        _ => {}
    }
}

async fn desk_session(hub: Arc<Hub>, socket: WebSocket) {
    let mut rx = hub.desks.subscribe();
    let (mut sink, mut stream) = socket.split();
    let mut init = vec![hub.state_msg(), json!({"t": "info", "v": hub.info()}).to_string()];
    let caps = hub.caps.lock().unwrap().clone();
    if !caps.is_null() {
        init.push(json!({"t": "caps", "v": caps}).to_string());
    }
    if let Some(c) = hub.codec.lock().unwrap().clone() {
        init.push(json!({"t": "codec", "v": c}).to_string());
    }
    let connected = hub.phone.lock().unwrap().as_ref().map(|p| p.link);
    init.push(json!({"t": "phone", "connected": connected.is_some(), "link": connected}).to_string());
    for s in init {
        if sink.send(Message::Text(s.into())).await.is_err() {
            return;
        }
    }
    hub.request_keyframe();
    // A hidden (minimized) window pauses its video so it cannot fall behind.
    let mut video_on = true;
    hub.viewers.fetch_add(1, Ordering::Relaxed);
    struct Viewer(Arc<Hub>, bool);
    impl Drop for Viewer {
        fn drop(&mut self) {
            if self.1 {
                self.0.viewers.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }
    let mut viewer = Viewer(hub.clone(), true);
    loop {
        tokio::select! {
            out = rx.recv() => {
                let msg = match out {
                    Ok(Out::Text(s)) => Message::Text(s.into()),
                    Ok(Out::Bin(b)) => {
                        if !video_on && b.first() == Some(&1) { continue; }
                        Message::Binary(b)
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Missed video: ask for a fresh keyframe.
                        let _ = sink.send(Message::Text(r#"{"t":"resync"}"#.into())).await;
                        hub.request_keyframe();
                        continue;
                    }
                    Err(_) => break,
                };
                if sink.send(msg).await.is_err() { break; }
            }
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break };
                // Binary from the panel: the background picture (tag 9, BGR).
                if let Message::Binary(b) = &msg {
                    if b.first() == Some(&9) {
                        hub.set_background(&b[1..]);
                    }
                    continue;
                }
                if let Message::Text(t) = msg {
                    if let Some(m) = parse_obj(&t) {
                        // Pairing controls: panel only (never accepted from a phone).
                        match m.get("t").and_then(Value::as_str) {
                            Some("pairRequired") => {
                                hub.pairing.set_required(m.get("on").and_then(Value::as_bool).unwrap_or(true));
                                hub.send_info();
                                continue;
                            }
                            Some("update") => {
                                let h = hub.clone();
                                tokio::task::spawn_blocking(move || crate::update::install(&|| h.send_info()));
                                continue;
                            }
                            Some("checkUpdate") => {
                                crate::update::set_checking();
                                hub.send_info();
                                let h = hub.clone();
                                tokio::spawn(async move {
                                    let _ = tokio::task::spawn_blocking(crate::update::check).await;
                                    h.send_info();
                                });
                                continue;
                            }
                            Some("forgetPhones") => {
                                hub.pairing.forget_all();
                                tracing::info!("pairing: all phones forgotten");
                                hub.send_info();
                                continue;
                            }
                            _ => {}
                        }
                        if m.get("t").and_then(Value::as_str) == Some("video") {
                            let on = m.get("on").and_then(Value::as_bool).unwrap_or(true);
                            if on && !video_on {
                                hub.request_keyframe();
                            }
                            if on != viewer.1 {
                                if on { hub.viewers.fetch_add(1, Ordering::Relaxed); } else { hub.viewers.fetch_sub(1, Ordering::Relaxed); }
                                viewer.1 = on;
                            }
                            video_on = on;
                            continue;
                        }
                        if let Some(r) = handle_common(&hub, &m) {
                            if sink.send(Message::Text(r.into())).await.is_err() { break; }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod local_tests {
    use super::*;

    fn req(host: Option<&str>, origin: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Some(v) = host { h.insert(header::HOST, v.parse().unwrap()); }
        if let Some(v) = origin { h.insert(header::ORIGIN, v.parse().unwrap()); }
        h
    }

    #[test]
    fn trusts_only_this_pc() {
        let lo: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        let lan: SocketAddr = "192.168.1.9:5000".parse().unwrap();
        // The panel window and the USB phone app.
        assert!(local_request(&lo, &req(Some("127.0.0.1:47821"), Some("http://127.0.0.1:47821"))));
        assert!(local_request(&lo, &req(Some("127.0.0.1:47822"), None)));
        assert!(local_request(&lo, &req(Some("localhost:47821"), Some("http://localhost:47821"))));
        assert!(local_request(&lo, &req(Some("[::1]:47821"), None)));
        // A website in a browser on this PC, DNS rebinding, and the LAN.
        assert!(!local_request(&lo, &req(Some("127.0.0.1:47821"), Some("https://evil.example"))));
        assert!(!local_request(&lo, &req(Some("evil.example:47821"), Some("http://evil.example:47821"))));
        assert!(!local_request(&lo, &req(Some("127.0.0.1:47821"), Some("null"))));
        assert!(!local_request(&lan, &req(Some("127.0.0.1:47821"), None)));
    }
}

#[cfg(test)]
mod qr_tests {
    #[test]
    #[ignore]
    fn write_qr_sketch() {
        let c = qrcode::QrCode::with_error_correction_level(b"iruist://pair?h=192.168.1.20&p=47824&c=123456&n=DESKTOP-ABC&fp=efea4af21f352d6c800ec155e8190035a31d0baf2b7cbb5fcde9f93488f36a7a", qrcode::EcLevel::M).unwrap();
        std::fs::write(std::env::var("QR_OUT").unwrap(), super::qr_sketch(&c)).unwrap();
    }
}
