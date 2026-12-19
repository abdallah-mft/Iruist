//! Linux: "Iruist Microphone", a PulseAudio pipe source (PipeWire's pulse server has the
//! same module). The sound server reads raw PCM from a FIFO that this app writes at the
//! audio rate, so this app's clock paces the microphone; call apps record from the source
//! like from any microphone. The module is loaded at start and unloaded at exit (`shutdown`),
//! so nothing stays behind in the sound settings.

use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};

use super::AudioOut;

const RATE: u32 = 48_000;
const SOURCE: &str = "iruist_mic";
const NAME: &str = "Iruist Microphone";
const CHUNK_MS: u32 = 10;
/// Audio written but not yet read by the server. A server that reads on its own clock
/// (PipeWire) may fall behind ours; above this a chunk is skipped so latency stays low.
const MAX_QUEUED_MS: u32 = 40;

/// The loaded module, unloaded by `shutdown` or when the handle is dropped.
static MODULE: Mutex<Option<String>> = Mutex::new(None);

pub struct AudioHandle {
    pub out: AudioOut,
    stop: Arc<AtomicBool>,
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        shutdown();
    }
}

/// Takes the microphone out of the sound server. Call before the app exits: threads are
/// not unwound at exit, so the handle's own cleanup would not run.
pub fn shutdown() {
    if let Some(m) = MODULE.lock().unwrap().take() {
        let _ = pactl(&["unload-module", &m]);
    }
}

fn pactl(args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("pactl").args(args).output().context("pactl not found (install pulseaudio-utils)")?;
    if !out.status.success() {
        bail!("pactl {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A source from an earlier run that did not exit cleanly.
fn unload_stale() {
    let Ok(list) = pactl(&["list", "short", "modules"]) else { return };
    for l in list.lines().filter(|l| l.contains(&format!("source_name={SOURCE}"))) {
        if let Some(id) = l.split_whitespace().next() {
            let _ = pactl(&["unload-module", id]);
        }
    }
}

/// No device picker on Linux: the microphone is always Iruist's own.
pub fn find_device_names() -> Vec<String> {
    Vec::new()
}

pub fn open(_needles: &[&str]) -> anyhow::Result<AudioHandle> {
    unload_stale();
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let fifo = dir.join("iruist-mic");
    let _ = std::fs::remove_file(&fifo);
    let module = pactl(&[
        "load-module",
        "module-pipe-source",
        &format!("source_name={SOURCE}"),
        &format!("file={}", fifo.display()),
        "format=s16le",
        &format!("rate={RATE}"),
        "channels=1",
        // This quoting is the form both PulseAudio and PipeWire's pulse server parse.
        &format!("source_properties='device.description=\"{NAME}\"'"),
    ])
    .context("could not add the microphone to the sound server")?;
    // The server holds the read end; writes never block (a full FIFO drops the chunk).
    let mut pipe = match std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&fifo) {
        Ok(f) => f,
        Err(e) => {
            let _ = pactl(&["unload-module", &module]);
            bail!("open {}: {e}", fifo.display());
        }
    };
    *MODULE.lock().unwrap() = Some(module);
    let out = AudioOut::new(RATE, NAME.into());
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (out, stop) = (out.clone(), stop.clone());
        std::thread::Builder::new().name("mic".into()).spawn(move || {
            let frames = (RATE * CHUNK_MS / 1000) as usize;
            let max_queued = (RATE * MAX_QUEUED_MS / 1000 * 2) as i32;
            let mut buf = vec![0u8; frames * 2];
            let tick = Duration::from_millis(CHUNK_MS as u64);
            let mut next = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                next += tick;
                match next.checked_duration_since(Instant::now()) {
                    Some(d) => std::thread::sleep(d),
                    // Fell far behind (suspend, a stall): start the clock again.
                    None if Instant::now() - next > tick * 10 => next = Instant::now(),
                    None => {}
                }
                let mut queued: libc::c_int = 0;
                // SAFETY: FIONREAD writes one int, the bytes waiting in the pipe.
                unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &mut queued) };
                if queued > max_queued {
                    continue;
                }
                out.pull(frames, |i, s| {
                    let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    buf[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                });
                let _ = pipe.write_all(&buf);
            }
        })?;
    }
    tracing::info!("virtual mic: \"{NAME}\" ({SOURCE}) @ {RATE} Hz");
    Ok(AudioHandle { out, stop })
}
