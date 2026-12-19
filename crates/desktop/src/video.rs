//! Decode thread: H.264 Annex B -> YUV -> ePTZ render -> virtual camera.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::Bytes;
use iruist_eptz::Smoother;

use crate::decode::Decoder;
use crate::render::{View, Yuv, render_bgr};
use crate::vcam::VirtualCamera;

pub struct VideoIn {
    pub keyframe: bool,
    pub data: Bytes,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DecodeStats {
    pub width: u32,
    pub height: u32,
    pub decode_ms: f32,
    pub render_ms: f32,
    pub vcam: bool,
    pub vcam_in_use: bool,
    pub errors: u64,
}

pub struct Shared {
    pub view: Mutex<View>,
    pub stats: Mutex<DecodeStats>,
    /// Set when the decoder needs a keyframe (error / startup).
    pub want_keyframe: std::sync::atomic::AtomicBool,
    /// Packets sent to the decode thread but not yet taken.
    pub queued: std::sync::atomic::AtomicUsize,
    /// An app is reading the virtual camera. When none is, decoding and rendering stop (CPU idle).
    pub vcam_active: std::sync::atomic::AtomicBool,
    /// Look and background effects for the virtual camera.
    pub effects: Mutex<crate::effects::Settings>,
}

/// A decoded picture copied out of the decoder, handed to the render thread.
struct Planes {
    w: usize,
    h: usize,
    sy: usize,
    suv: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

/// Latest-frame mailbox: the decoder overwrites, the renderer takes. Buffers are recycled.
#[derive(Default)]
struct Mailbox {
    latest: Option<Planes>,
    free: Option<Planes>,
    closed: bool,
}

type Slot = Arc<(Mutex<Mailbox>, std::sync::Condvar)>;

pub fn run(rx: Receiver<VideoIn>, shared: Arc<Shared>, out_w: u32, out_h: u32) {
    let slot: Slot = Arc::new((Mutex::new(Mailbox::default()), std::sync::Condvar::new()));
    {
        let (slot, shared) = (slot.clone(), shared.clone());
        let _ = std::thread::Builder::new().name("render".into()).spawn(move || render_loop(slot, shared, out_w, out_h));
    }
    decode_loop(rx, &shared, &slot);
    let (m, cv) = &*slot;
    m.lock().unwrap().closed = true;
    cv.notify_all();
}

fn decode_loop(rx: Receiver<VideoIn>, shared: &Shared, slot: &Slot) {
    let mut dec = match Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            tracing::error!("H.264 decoder unavailable: {e}");
            return;
        }
    };
    let mut synced = false;
    let mut decode_ewma = 0.0f32;
    let mut active = false;
    loop {
        let Ok(mut pkt) = rx.recv() else { return };
        shared.queued.fetch_sub(1, Ordering::Relaxed);
        loop {
            // Nobody reads the virtual camera: skip the work, resync with a keyframe when someone does.
            let now_active = shared.vcam_active.load(Ordering::Relaxed);
            if now_active != active {
                active = now_active;
                synced = false;
                if active {
                    shared.want_keyframe.store(true, Ordering::Relaxed);
                } else {
                    shared.stats.lock().unwrap().decode_ms = 0.0;
                }
            }
            if !active {
                // nothing: packet dropped
            } else if !synced && !pkt.keyframe {
                shared.want_keyframe.store(true, Ordering::Relaxed);
            } else {
                synced = true;
                let t = Instant::now();
                let mut got = false;
                // Every frame is decoded (references); only the newest is handed on.
                let r = dec.decode(&pkt.data, |src| {
                    got = true;
                    let (m, cv) = &**slot;
                    let mut mb = m.lock().unwrap();
                    let mut p = mb.free.take().or_else(|| mb.latest.take()).unwrap_or(Planes {
                        w: 0, h: 0, sy: 0, suv: 0, y: Vec::new(), u: Vec::new(), v: Vec::new(),
                    });
                    drop(mb);
                    p.w = src.w;
                    p.h = src.h;
                    p.sy = src.sy;
                    p.suv = src.suv;
                    p.y.clear();
                    p.y.extend_from_slice(src.y);
                    p.u.clear();
                    p.u.extend_from_slice(src.u);
                    p.v.clear();
                    p.v.extend_from_slice(src.v);
                    let mut mb = m.lock().unwrap();
                    if let Some(old) = mb.latest.replace(p) {
                        mb.free = Some(old);
                    }
                    cv.notify_one();
                });
                match r {
                    Ok(()) => {
                        if got {
                            decode_ewma = decode_ewma * 0.9 + t.elapsed().as_secs_f32() * 100.0;
                            shared.stats.lock().unwrap().decode_ms = decode_ewma;
                        }
                    }
                    Err(e) => {
                        let n = {
                            let mut st = shared.stats.lock().unwrap();
                            st.errors += 1;
                            st.errors
                        };
                        if n <= 5 || n % 100 == 0 {
                            tracing::warn!(n, key = pkt.keyframe, bytes = pkt.data.len(), "decode error: {e}");
                        }
                        synced = false;
                        dec.note_error();
                        if let Ok(d) = Decoder::new() {
                            dec = d;
                        }
                        shared.want_keyframe.store(true, Ordering::Relaxed);
                    }
                }
            }
            match rx.try_recv() {
                Ok(p) => {
                    shared.queued.fetch_sub(1, Ordering::Relaxed);
                    pkt = p
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }
}

fn render_loop(slot: Slot, shared: Arc<Shared>, out_w: u32, out_h: u32) {
    // Tried again every few seconds while it fails: the camera may be set up while the app runs.
    let mut vcam: Option<VirtualCamera> = None;
    let mut vcam_tried: Option<Instant> = None;
    let mut vcam_warned = false;
    let mut out = vec![0u8; (out_w * out_h * 3) as usize];
    let mut smoother = Smoother::new(Default::default(), 0.12);
    let mut last_render = Instant::now();
    let mut render_ewma = 0.0f32;
    let mut last_check = Instant::now() - std::time::Duration::from_secs(1);
    let mut card: Option<Vec<u8>> = None;
    let mut fx = crate::effects::Effects::new();
    let (m, cv) = &*slot;
    loop {
        let planes = {
            let mut mb = m.lock().unwrap();
            loop {
                if mb.closed {
                    return;
                }
                if let Some(p) = mb.latest.take() {
                    break Some(p);
                }
                let (g, to) = cv.wait_timeout(mb, std::time::Duration::from_millis(500)).unwrap();
                mb = g;
                if to.timed_out() {
                    break None;
                }
            }
        };
        // Is an app (Zoom, OBS, CameraThing...) reading the virtual camera? Checked even without video.
        if last_check.elapsed().as_millis() >= 500 {
            last_check = Instant::now();
            if vcam.is_none() && vcam_tried.is_none_or(|t| t.elapsed().as_secs() >= 5) {
                vcam_tried = Some(Instant::now());
                match VirtualCamera::open(out_w, out_h) {
                    Ok(v) => vcam = Some(v),
                    Err(e) if !vcam_warned => {
                        tracing::warn!("virtual camera unavailable: {e:#}");
                        vcam_warned = true;
                    }
                    Err(_) => {}
                }
                shared.stats.lock().unwrap().vcam = vcam.is_some();
            }
            if let Some(v) = &vcam {
                let used = v.is_connected();
                shared.stats.lock().unwrap().vcam_in_use = used;
                shared.vcam_active.store(used, Ordering::Relaxed);
            }
        }
        let Some(p) = planes else {
            // No video for a while: show the Iruist card instead of a frozen picture.
            if let Some(v) = &vcam {
                if shared.vcam_active.load(Ordering::Relaxed) && last_render.elapsed().as_secs_f32() > 1.5 {
                    // Drawn once, then reused.
                    let card = card.get_or_insert_with(|| {
                        let mut b = vec![0u8; out.len()];
                        placeholder(&mut b, out_w as usize, out_h as usize);
                        b
                    });
                    v.send(card);
                }
            }
            continue;
        };
        let mut view = *shared.view.lock().unwrap();
        smoother.set_target(view.viewport);
        let now = Instant::now();
        view.viewport = smoother.step(now.duration_since(last_render).as_secs_f32().min(0.1));
        last_render = now;
        let src = Yuv { w: p.w, h: p.h, y: &p.y, u: &p.u, v: &p.v, sy: p.sy, suv: p.suv };
        render_bgr(&src, view, &mut out, out_w as usize, out_h as usize);
        let settings = shared.effects.lock().unwrap().clone();
        fx.apply(&settings, &mut out, out_w as usize, out_h as usize);
        if let Some(v) = &vcam {
            v.send(&out);
        }
        render_ewma = render_ewma * 0.9 + now.elapsed().as_secs_f32() * 100.0;
        {
            let mut s = shared.stats.lock().unwrap();
            s.width = p.w as u32;
            s.height = p.h as u32;
            s.render_ms = render_ewma;
        }
        let mut mb = m.lock().unwrap();
        if mb.free.is_none() {
            mb.free = Some(p);
        }
    }
}

/// "Waiting for phone" card in the app colors: midnight, lens rings, sage dot. BGR, top-down.
fn placeholder(out: &mut [u8], w: usize, h: usize) {
    use rayon::prelude::*;
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let r = h as f32 * 0.16;
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let d = (dx * dx + dy * dy).sqrt();
            let dot = ((dx - r * 1.05).powi(2) + (dy + r * 1.05).powi(2)).sqrt();
            let mut c = [29u8, 15, 11];
            let ring = |rad: f32, half: f32| (half + 0.5 - (d - rad).abs()).clamp(0.0, 1.0);
            let mix = |c: &mut [u8; 3], o: [u8; 3], a: f32| {
                for i in 0..3 {
                    c[i] = (c[i] as f32 + (o[i] as f32 - c[i] as f32) * a) as u8;
                }
            };
            mix(&mut c, [255, 202, 207], ring(r, r * 0.07));
            mix(&mut c, [174, 227, 250], ring(r * 0.55, r * 0.1));
            mix(&mut c, [255, 202, 207], (r * 0.2 + 0.5 - d).clamp(0.0, 1.0));
            mix(&mut c, [164, 199, 156], (r * 0.16 + 0.5 - dot).clamp(0.0, 1.0));
            row[x * 3..x * 3 + 3].copy_from_slice(&c);
        }
    });
}
