//! Virtual microphone: phone audio goes into a buffer here, and a backend plays it where
//! call apps can record it. Windows: a virtual cable's playback side (VB-Audio "CABLE
//! Input"; apps record "CABLE Output"). Linux: Iruist's own "Iruist Microphone" source in
//! PulseAudio or PipeWire, nothing to install.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod cable;
#[cfg(windows)]
pub use cable::{find_device_names, open};

#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
pub use pulse::{find_device_names, open, shutdown};

/// Nothing to clean up: the cable is a device of its own.
#[cfg(windows)]
pub fn shutdown() {}

struct Ring {
    buf: VecDeque<f32>,
    rate: u32,
    /// Fractional resampler position carried across chunks.
    pos: f64,
    last: f32,
}

#[derive(Clone)]
pub struct AudioOut {
    ring: Arc<Mutex<Ring>>,
    pub device: String,
}

const TARGET_MS: usize = 40;
const MAX_MS: usize = 150;

impl AudioOut {
    /// A buffer that hands out audio at `rate` Hz for the output called `device`.
    fn new(rate: u32, device: String) -> Self {
        let ring = Ring { buf: VecDeque::with_capacity(rate as usize), rate, pos: 0.0, last: 0.0 };
        Self { ring: Arc::new(Mutex::new(ring)), device }
    }

    /// Takes `frames` samples for the output; silence where the phone sent none.
    fn pull(&self, frames: usize, mut put: impl FnMut(usize, f32)) {
        let mut g = self.ring.lock().unwrap();
        for i in 0..frames {
            put(i, g.buf.pop_front().unwrap_or(0.0));
        }
    }

    /// Push mono s16le PCM at `in_rate`.
    pub fn push(&self, pcm: &[u8], in_rate: u32) {
        // Real phone rates only: a bogus tiny rate would make the resampler loop for ages.
        if !(8_000..=192_000).contains(&in_rate) {
            return;
        }
        let mut g = self.ring.lock().unwrap();
        let step = in_rate as f64 / g.rate as f64;
        let samples: Vec<f32> =
            pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        // Linear resample; `pos` indexes into [last, samples...].
        let mut pos = g.pos;
        let n = samples.len() as f64;
        let at = |i: isize, last: f32| if i < 0 { last } else { samples[i as usize] };
        let last = g.last;
        while pos < n {
            let i = pos.floor() as isize - 1;
            let f = (pos - pos.floor()) as f32;
            let a = at(i, last);
            let b = at(i + 1, last);
            g.buf.push_back(a + (b - a) * f);
            pos += step;
        }
        g.pos = pos - n;
        if let Some(&l) = samples.last() {
            g.last = l;
        }
        // Keep latency bounded: drop the oldest audio if we fell behind.
        let max = g.rate as usize * MAX_MS / 1000;
        if g.buf.len() > max {
            let target = g.rate as usize * TARGET_MS / 1000;
            let drop = g.buf.len() - target;
            g.buf.drain(..drop);
        }
    }

    pub fn buffered_ms(&self) -> f32 {
        let g = self.ring.lock().unwrap();
        g.buf.len() as f32 * 1000.0 / g.rate as f32
    }
}
