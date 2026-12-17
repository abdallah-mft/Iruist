//! Decode thread: H.264 Annex B -> YUV -> ePTZ render -> virtual camera.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::Bytes;
use iruist_eptz::Smoother;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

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
}

pub fn run(rx: Receiver<VideoIn>, shared: Arc<Shared>, out_w: u32, out_h: u32) {
    let vcam = match VirtualCamera::open(out_w, out_h) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!("virtual camera unavailable: {e:#}");
            None
        }
    };
    shared.stats.lock().unwrap().vcam = vcam.is_some();
    let mut out = vec![0u8; (out_w * out_h * 3) as usize];
    let mut dec = Decoder::new().expect("openh264 decoder");
    let mut synced = false;
    let mut smoother = Smoother::new(Default::default(), 0.12);
    let mut last_render = Instant::now();
    let mut decode_ewma = 0.0f32;
    let mut render_ewma = 0.0f32;
    let mut last_check = Instant::now();

    loop {
        let Ok(mut pkt) = rx.recv() else { return };
        shared.queued.fetch_sub(1, Ordering::Relaxed);
        loop {
            if !synced && !pkt.keyframe {
                shared.want_keyframe.store(true, Ordering::Relaxed);
            } else {
                synced = true;
                let t = Instant::now();
                // Render only the newest frame when the decoder falls behind.
                let more_queued = shared.queued.load(Ordering::Relaxed) > 0;
                match dec.decode(&pkt.data) {
                    Ok(Some(yuv)) => {
                        decode_ewma = decode_ewma * 0.9 + t.elapsed().as_secs_f32() * 100.0;
                        if !more_queued {
                            let (w, h) = yuv.dimensions();
                            let (sy, su, _) = yuv.strides();
                            let mut view = *shared.view.lock().unwrap();
                            smoother.set_target(view.viewport);
                            let now = Instant::now();
                            view.viewport = smoother.step(now.duration_since(last_render).as_secs_f32().min(0.1));
                            last_render = now;
                            let t2 = Instant::now();
                            let src = Yuv { w, h, y: yuv.y(), u: yuv.u(), v: yuv.v(), sy, suv: su };
                            render_bgr(&src, view, &mut out, out_w as usize, out_h as usize);
                            if let Some(v) = &vcam {
                                v.send(&out);
                            }
                            render_ewma = render_ewma * 0.9 + t2.elapsed().as_secs_f32() * 100.0;
                            let mut s = shared.stats.lock().unwrap();
                            s.width = w as u32;
                            s.height = h as u32;
                            s.decode_ms = decode_ewma;
                            s.render_ms = render_ewma;
                        }
                    }
                    Ok(None) => {}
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
                        dec = Decoder::new().expect("openh264 decoder");
                        shared.want_keyframe.store(true, Ordering::Relaxed);
                    }
                }
            }
            if last_check.elapsed().as_millis() > 500 {
                last_check = Instant::now();
                if let Some(v) = &vcam {
                    shared.stats.lock().unwrap().vcam_in_use = v.is_connected();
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

