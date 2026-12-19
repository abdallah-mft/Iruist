//! Windows: plays the phone audio into a virtual cable's playback endpoint through cpal.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::AudioOut;

pub struct AudioHandle {
    _stream: cpal::Stream,
    pub out: AudioOut,
}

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
    let out = AudioOut::new(rate, name.clone());
    let src = out.clone();
    let fill = move |put: &mut dyn FnMut(usize, f32), frames: usize| {
        src.pull(frames, |i, s| {
            for c in 0..channels {
                put(i * channels + c, s);
            }
        });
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
    Ok(AudioHandle { _stream: stream, out })
}
