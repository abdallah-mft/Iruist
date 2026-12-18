//! Virtual microphone: plays phone audio into a virtual cable's render
//! endpoint (VB-Audio "CABLE Input"); apps record from "CABLE Output".

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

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

pub struct AudioHandle {
    _stream: cpal::Stream,
    pub out: AudioOut,
}

const TARGET_MS: usize = 40;
const MAX_MS: usize = 150;

pub fn find_device_names() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map(|it| it.filter_map(|d| d.description().ok().map(|x| x.name().to_string())).collect())
        .unwrap_or_default()
}

/// Open the first output device whose name contains one of `needles`.
pub fn open(needles: &[&str]) -> anyhow::Result<AudioHandle> {
    let host = cpal::default_host();
    let dev = host
        .output_devices()?
        .find(|d| {
            d.description()
                .map(|x| {
                    let n = x.name().to_lowercase();
                    needles.iter().any(|k| n.contains(&k.to_lowercase()))
                })
                .unwrap_or(false)
        })
        .ok_or_else(|| anyhow::anyhow!("no virtual cable output found (install VB-Audio Cable)"))?;
    let name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
    let cfg = dev.default_output_config()?;
    let channels = cfg.channels() as usize;
    let rate = cfg.sample_rate();
    let ring = Arc::new(Mutex::new(Ring { buf: VecDeque::with_capacity(rate as usize), rate, pos: 0.0, last: 0.0 }));
    let r2 = ring.clone();
    let fill = move |out: &mut dyn FnMut(usize, f32), frames: usize| {
        let mut g = r2.lock().unwrap();
        for i in 0..frames {
            let s = g.buf.pop_front().unwrap_or(0.0);
            for c in 0..channels {
                out(i * channels + c, s);
            }
        }
    };
    let err = |e| tracing::warn!("audio stream error: {e}");
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_output_stream::<f32, _, _>(
            cfg.config(),
            move |data, _| {
                let n = data.len() / channels;
                fill(&mut |i, s| data[i] = s, n)
            },
            err,
            None,
        )?,
        cpal::SampleFormat::I16 => dev.build_output_stream::<i16, _, _>(
            cfg.config(),
            move |data, _| {
                let n = data.len() / channels;
                fill(&mut |i, s| data[i] = (s * 32767.0) as i16, n)
            },
            err,
            None,
        )?,
        f => anyhow::bail!("unsupported sample format {f:?}"),
    };
    stream.play()?;
    tracing::info!("virtual mic -> {name} @ {rate} Hz");
    Ok(AudioHandle { _stream: stream, out: AudioOut { ring, device: name } })
}

impl AudioOut {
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
