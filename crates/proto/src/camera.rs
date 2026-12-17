//! Camera model shared by phone and desktop.
//!
//! The phone is authoritative: it owns a [`CameraState`], applies
//! [`Control`]s from either UI, clamps them against [`Capabilities`] and
//! broadcasts the resulting state. Both UIs render from the broadcast.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LensKind {
    UltraWide,
    Wide,
    Telephoto,
    Front,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VideoCodec {
    H264,
    Hevc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VideoMode {
    pub width: u16,
    pub height: u16,
    pub fps: u16,
}

impl VideoMode {
    pub const HD_30: Self = Self::new(1280, 720, 30);
    pub const HD_60: Self = Self::new(1280, 720, 60);
    pub const FHD_30: Self = Self::new(1920, 1080, 30);
    pub const FHD_60: Self = Self::new(1920, 1080, 60);
    pub const UHD_30: Self = Self::new(3840, 2160, 30);
    pub const ALL: [Self; 5] = [Self::HD_30, Self::HD_60, Self::FHD_30, Self::FHD_60, Self::UHD_30];

    pub const fn new(width: u16, height: u16, fps: u16) -> Self {
        Self { width, height, fps }
    }

    /// Reasonable default bitrate for this mode (H.264), kbps.
    pub fn default_bitrate_kbps(&self) -> u32 {
        let px_per_s = self.width as u64 * self.height as u64 * self.fps as u64;
        // ~0.1 bit per pixel, clamped. 1080p30 -> ~6 Mbps, 4K30 -> ~25 Mbps.
        ((px_per_s / 10_000) as u32).clamp(2_000, 40_000)
    }

    pub fn label(&self) -> String {
        format!("{}p{}", self.height, self.fps)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RangeF {
    pub min: f32,
    pub max: f32,
}

impl RangeF {
    pub fn clamp(&self, v: f32) -> f32 {
        v.clamp(self.min, self.max)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeI {
    pub min: i64,
    pub max: i64,
}

impl RangeI {
    pub fn clamp(&self, v: i64) -> i64 {
        v.clamp(self.min, self.max)
    }
}

/// Everything one physical (or logical) lens can do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LensCaps {
    /// Platform camera id (Camera2 id / AVCaptureDevice uniqueID).
    pub id: String,
    pub kind: LensKind,
    /// Equivalent zoom factor relative to the main wide lens (0.5, 1, 3...).
    pub relative_zoom: f32,
    pub modes: Vec<VideoMode>,
    /// Native zoom ratio range (Camera2 CONTROL_ZOOM_RATIO_RANGE).
    pub zoom: RangeF,
    /// Exposure compensation in steps; `ev_step` = EV per step.
    pub ev: RangeI,
    pub ev_step: f32,
    /// None when manual sensor control is unsupported.
    pub iso: Option<RangeI>,
    pub shutter_ns: Option<RangeI>,
    /// Manual focus range in diopters (0 = infinity). None = fixed focus.
    pub focus_diopters: Option<RangeF>,
    pub manual_wb: bool,
    pub torch: bool,
    pub stabilization: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Capabilities {
    pub device_model: String,
    pub os: String,
    pub lenses: Vec<LensCaps>,
    pub codecs: Vec<VideoCodec>,
    pub max_bitrate_kbps: u32,
    pub has_mic: bool,
}

impl Capabilities {
    pub fn lens(&self, id: &str) -> Option<&LensCaps> {
        self.lenses.iter().find(|l| l.id == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Focus {
    /// Continuous video autofocus.
    Auto,
    /// Manual distance in diopters (0 = infinity).
    Manual(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WbPreset {
    Incandescent,
    Fluorescent,
    Daylight,
    Cloudy,
    Shade,
}

impl WbPreset {
    pub fn kelvin(self) -> u16 {
        match self {
            Self::Incandescent => 2800,
            Self::Fluorescent => 4000,
            Self::Daylight => 5500,
            Self::Cloudy => 6500,
            Self::Shade => 7500,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhiteBalance {
    Auto,
    /// AWB lock at the current value.
    Locked,
    Preset(WbPreset),
    Kelvin(u16),
}

pub const KELVIN_RANGE: RangeI = RangeI { min: 2000, max: 10_000 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    pub fn degrees(self) -> u16 {
        match self {
            Self::R0 => 0,
            Self::R90 => 90,
            Self::R180 => 180,
            Self::R270 => 270,
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::R0 => Self::R90,
            Self::R90 => Self::R180,
            Self::R180 => Self::R270,
            Self::R270 => Self::R0,
        }
    }
}

/// Digital pan/tilt/zoom viewport. Normalized to the source frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    /// 1.0 = full frame. Max [`MAX_EPTZ_ZOOM`].
    pub zoom: f32,
    /// Center, 0..1 in source coordinates.
    pub cx: f32,
    pub cy: f32,
}

pub const MAX_EPTZ_ZOOM: f32 = 8.0;

impl Default for Viewport {
    fn default() -> Self {
        Self { zoom: 1.0, cx: 0.5, cy: 0.5 }
    }
}

impl Viewport {
    /// Clamp zoom and keep the crop window inside the frame.
    pub fn clamped(self) -> Self {
        let zoom = if self.zoom.is_finite() { self.zoom.clamp(1.0, MAX_EPTZ_ZOOM) } else { 1.0 };
        let half = 0.5 / zoom;
        let c = |v: f32| if v.is_finite() { v.clamp(half, 1.0 - half) } else { 0.5 };
        Self { zoom, cx: c(self.cx), cy: c(self.cy) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub viewport: Viewport,
    /// Lens the preset was saved on (switch back when recalled).
    pub lens_id: Option<String>,
}

pub const MAX_PRESETS: usize = 16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraState {
    pub lens_id: String,
    pub mode: VideoMode,
    pub codec: VideoCodec,
    pub bitrate_kbps: u32,
    /// Let the sender lower bitrate on congestion.
    pub adaptive_bitrate: bool,

    pub ev_index: i64,
    pub ae_lock: bool,
    /// Manual ISO. With `shutter_ns` set, full manual exposure.
    pub iso: Option<i64>,
    pub shutter_ns: Option<i64>,
    pub focus: Focus,
    pub white_balance: WhiteBalance,
    pub torch: bool,
    pub stabilization: bool,

    /// Optical / sensor zoom ratio applied on the phone.
    pub optical_zoom: f32,
    /// Digital ePTZ applied on the receiver (and mirrored in phone preview).
    pub viewport: Viewport,
    pub presets: Vec<Preset>,

    pub mirror: bool,
    pub flip: bool,
    pub rotation: Rotation,
    pub grid: bool,

    pub mic_enabled: bool,
    pub noise_suppression: bool,
    /// Phone screen pure black while streaming.
    pub stealth: bool,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            lens_id: String::new(),
            mode: VideoMode::FHD_30,
            codec: VideoCodec::H264,
            bitrate_kbps: VideoMode::FHD_30.default_bitrate_kbps(),
            adaptive_bitrate: true,
            ev_index: 0,
            ae_lock: false,
            iso: None,
            shutter_ns: None,
            focus: Focus::Auto,
            white_balance: WhiteBalance::Auto,
            torch: false,
            stabilization: false,
            optical_zoom: 1.0,
            viewport: Viewport::default(),
            presets: Vec::new(),
            mirror: false,
            flip: false,
            rotation: Rotation::R0,
            grid: false,
            mic_enabled: true,
            noise_suppression: true,
            stealth: false,
        }
    }
}

/// A single user intent. Sent by either side; applied by the phone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Control {
    Lens(String),
    Mode(VideoMode),
    Codec(VideoCodec),
    Bitrate(u32),
    AdaptiveBitrate(bool),
    Ev(i64),
    AeLock(bool),
    Iso(Option<i64>),
    Shutter(Option<i64>),
    Focus(Focus),
    WhiteBalance(WhiteBalance),
    Torch(bool),
    Stabilization(bool),
    OpticalZoom(f32),
    Viewport(Viewport),
    /// Relative pan in source-normalized units (drag delta / view size / zoom).
    Pan { dx: f32, dy: f32 },
    Recenter,
    SavePreset(String),
    RecallPreset(usize),
    DeletePreset(usize),
    Mirror(bool),
    Flip(bool),
    Rotation(Rotation),
    Grid(bool),
    Mic(bool),
    NoiseSuppression(bool),
    Stealth(bool),
}

/// Which parts of the pipeline a control change touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effects {
    /// Camera session must be reopened (lens / resolution / fps).
    pub reopen_camera: bool,
    /// Encoder must be reconfigured (codec / resolution).
    pub reconfigure_encoder: bool,
    /// Only a capture-request parameter changed.
    pub capture_request: bool,
    /// Only bitrate changed (can be applied live).
    pub bitrate: bool,
}

impl CameraState {
    /// Initial state for a device: main wide lens, best default mode.
    pub fn initial_for(caps: &Capabilities) -> Self {
        let mut s = Self::default();
        if let Some(l) = caps
            .lenses
            .iter()
            .find(|l| l.kind == LensKind::Wide)
            .or_else(|| caps.lenses.first())
        {
            s.lens_id = l.id.clone();
            if !l.modes.contains(&s.mode)
                && let Some(m) = l.modes.first() {
                    s.mode = *m;
                }
        }
        s.bitrate_kbps = s.mode.default_bitrate_kbps().min(caps.max_bitrate_kbps.max(1_000));
        s
    }

    /// Apply a control, clamped to capabilities. Returns what must be redone.
    pub fn apply(&mut self, c: Control, caps: &Capabilities) -> Effects {
        let mut fx = Effects::default();
        let lens = caps.lens(&self.lens_id).cloned();
        match c {
            Control::Lens(id) => {
                if let Some(l) = caps.lens(&id)
                    && id != self.lens_id {
                        self.lens_id = id;
                        if !l.modes.contains(&self.mode)
                            && let Some(m) = best_mode_fallback(&l.modes, self.mode) {
                                self.mode = m;
                            }
                        // Reset per-lens manual values that may be out of range.
                        self.optical_zoom = l.zoom.clamp(1.0);
                        self.focus = Focus::Auto;
                        if !l.torch {
                            self.torch = false;
                        }
                        fx.reopen_camera = true;
                        fx.reconfigure_encoder = true;
                    }
            }
            Control::Mode(m) => {
                let ok = lens.as_ref().is_none_or(|l| l.modes.contains(&m));
                if ok && m != self.mode {
                    self.mode = m;
                    self.bitrate_kbps = m.default_bitrate_kbps().min(caps.max_bitrate_kbps.max(1_000));
                    fx.reopen_camera = true;
                    fx.reconfigure_encoder = true;
                }
            }
            Control::Codec(c) => {
                if caps.codecs.contains(&c) && c != self.codec {
                    self.codec = c;
                    fx.reconfigure_encoder = true;
                }
            }
            Control::Bitrate(b) => {
                self.bitrate_kbps = b.clamp(500, caps.max_bitrate_kbps.max(500));
                fx.bitrate = true;
            }
            Control::AdaptiveBitrate(v) => self.adaptive_bitrate = v,
            Control::Ev(v) => {
                self.ev_index = lens.as_ref().map_or(0, |l| l.ev.clamp(v));
                fx.capture_request = true;
            }
            Control::AeLock(v) => {
                self.ae_lock = v;
                fx.capture_request = true;
            }
            Control::Iso(v) => {
                self.iso = match (v, lens.as_ref().and_then(|l| l.iso)) {
                    (Some(v), Some(r)) => Some(r.clamp(v)),
                    _ => None,
                };
                fx.capture_request = true;
            }
            Control::Shutter(v) => {
                self.shutter_ns = match (v, lens.as_ref().and_then(|l| l.shutter_ns)) {
                    (Some(v), Some(r)) => {
                        // Never longer than one frame interval, or fps drops.
                        let frame_ns = 1_000_000_000 / self.mode.fps.max(1) as i64;
                        Some(r.clamp(v).min(frame_ns))
                    }
                    _ => None,
                };
                fx.capture_request = true;
            }
            Control::Focus(f) => {
                self.focus = match (f, lens.as_ref().and_then(|l| l.focus_diopters)) {
                    (Focus::Manual(d), Some(r)) => Focus::Manual(r.clamp(d)),
                    _ => Focus::Auto,
                };
                fx.capture_request = true;
            }
            Control::WhiteBalance(wb) => {
                let manual_ok = lens.as_ref().is_some_and(|l| l.manual_wb);
                self.white_balance = match wb {
                    WhiteBalance::Kelvin(k) if manual_ok => {
                        WhiteBalance::Kelvin(KELVIN_RANGE.clamp(k as i64) as u16)
                    }
                    WhiteBalance::Kelvin(_) => WhiteBalance::Auto,
                    other => other,
                };
                fx.capture_request = true;
            }
            Control::Torch(v) => {
                self.torch = v && lens.as_ref().is_some_and(|l| l.torch);
                fx.capture_request = true;
            }
            Control::Stabilization(v) => {
                self.stabilization = v && lens.as_ref().is_some_and(|l| l.stabilization);
                fx.capture_request = true;
            }
            Control::OpticalZoom(z) => {
                self.optical_zoom = lens.as_ref().map_or(1.0, |l| l.zoom.clamp(z));
                fx.capture_request = true;
            }
            Control::Viewport(v) => self.viewport = v.clamped(),
            Control::Pan { dx, dy } => {
                let v = self.viewport;
                self.viewport = Viewport { cx: v.cx + dx, cy: v.cy + dy, ..v }.clamped();
            }
            Control::Recenter => self.viewport = Viewport::default(),
            Control::SavePreset(name) => {
                if self.presets.len() < MAX_PRESETS {
                    let name: String = name.chars().take(32).collect();
                    self.presets.push(Preset {
                        name,
                        viewport: self.viewport,
                        lens_id: Some(self.lens_id.clone()),
                    });
                }
            }
            Control::RecallPreset(i) => {
                if let Some(p) = self.presets.get(i).cloned() {
                    self.viewport = p.viewport.clamped();
                    if let Some(id) = p.lens_id {
                        let more = self.apply(Control::Lens(id), caps);
                        fx.reopen_camera |= more.reopen_camera;
                        fx.reconfigure_encoder |= more.reconfigure_encoder;
                    }
                }
            }
            Control::DeletePreset(i) => {
                if i < self.presets.len() {
                    self.presets.remove(i);
                }
            }
            Control::Mirror(v) => self.mirror = v,
            Control::Flip(v) => self.flip = v,
            Control::Rotation(r) => self.rotation = r,
            Control::Grid(v) => self.grid = v,
            Control::Mic(v) => self.mic_enabled = v,
            Control::NoiseSuppression(v) => self.noise_suppression = v,
            Control::Stealth(v) => self.stealth = v,
        }
        fx
    }
}

/// Closest supported mode: same fps if possible, then nearest resolution.
fn best_mode_fallback(modes: &[VideoMode], want: VideoMode) -> Option<VideoMode> {
    modes.iter().copied().min_by_key(|m| {
        let fps_pen = if m.fps == want.fps { 0 } else { 1_000_000 };
        let px = |m: &VideoMode| m.width as i64 * m.height as i64;
        fps_pen + (px(m) - px(&want)).abs() / 1000
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample_caps() -> Capabilities {
        let lens = |id: &str, kind, rz, modes: Vec<VideoMode>| LensCaps {
            id: id.into(),
            kind,
            relative_zoom: rz,
            modes,
            zoom: RangeF { min: 1.0, max: 10.0 },
            ev: RangeI { min: -12, max: 12 },
            ev_step: 1.0 / 6.0,
            iso: Some(RangeI { min: 50, max: 3200 }),
            shutter_ns: Some(RangeI { min: 100_000, max: 500_000_000 }),
            focus_diopters: Some(RangeF { min: 0.0, max: 10.0 }),
            manual_wb: true,
            torch: kind != LensKind::Front,
            stabilization: true,
        };
        Capabilities {
            device_model: "Test".into(),
            os: "Android 15".into(),
            lenses: vec![
                lens("0", LensKind::Wide, 1.0, VideoMode::ALL.to_vec()),
                lens("1", LensKind::Front, 1.0, vec![VideoMode::HD_30, VideoMode::FHD_30]),
                lens("2", LensKind::UltraWide, 0.5, vec![VideoMode::FHD_30, VideoMode::FHD_60]),
            ],
            codecs: vec![VideoCodec::H264, VideoCodec::Hevc],
            max_bitrate_kbps: 50_000,
            has_mic: true,
        }
    }

    #[test]
    fn initial_picks_wide() {
        let caps = sample_caps();
        let s = CameraState::initial_for(&caps);
        assert_eq!(s.lens_id, "0");
        assert_eq!(s.mode, VideoMode::FHD_30);
    }

    #[test]
    fn lens_switch_falls_back_mode_and_torch() {
        let caps = sample_caps();
        let mut s = CameraState::initial_for(&caps);
        s.apply(Control::Mode(VideoMode::UHD_30), &caps);
        s.apply(Control::Torch(true), &caps);
        assert!(s.torch);
        let fx = s.apply(Control::Lens("1".into()), &caps);
        assert!(fx.reopen_camera);
        assert_eq!(s.mode, VideoMode::FHD_30);
        assert!(!s.torch, "front lens has no torch");
        // Unknown lens ignored.
        let fx = s.apply(Control::Lens("nope".into()), &caps);
        assert_eq!(fx, Effects::default());
        assert_eq!(s.lens_id, "1");
    }

    #[test]
    fn clamps_manual_values() {
        let caps = sample_caps();
        let mut s = CameraState::initial_for(&caps);
        s.apply(Control::Iso(Some(99_999)), &caps);
        assert_eq!(s.iso, Some(3200));
        s.apply(Control::Shutter(Some(1_000_000_000)), &caps);
        assert_eq!(s.shutter_ns, Some(1_000_000_000 / 30));
        s.apply(Control::Ev(-100), &caps);
        assert_eq!(s.ev_index, -12);
        s.apply(Control::WhiteBalance(WhiteBalance::Kelvin(50_000)), &caps);
        assert_eq!(s.white_balance, WhiteBalance::Kelvin(10_000));
        s.apply(Control::Focus(Focus::Manual(-3.0)), &caps);
        assert_eq!(s.focus, Focus::Manual(0.0));
        s.apply(Control::Bitrate(1), &caps);
        assert_eq!(s.bitrate_kbps, 500);
    }

    #[test]
    fn viewport_pan_and_presets() {
        let caps = sample_caps();
        let mut s = CameraState::initial_for(&caps);
        s.apply(Control::Pan { dx: 0.3, dy: 0.0 }, &caps);
        assert_eq!(s.viewport.cx, 0.5, "cannot pan at 1x");
        s.apply(Control::Viewport(Viewport { zoom: 4.0, cx: 0.5, cy: 0.5 }), &caps);
        s.apply(Control::Pan { dx: 1.0, dy: -1.0 }, &caps);
        assert_eq!(s.viewport.cx, 1.0 - 0.125);
        assert_eq!(s.viewport.cy, 0.125);
        s.apply(Control::SavePreset("face".into()), &caps);
        s.apply(Control::Recenter, &caps);
        assert_eq!(s.viewport, Viewport::default());
        s.apply(Control::RecallPreset(0), &caps);
        assert_eq!(s.viewport.zoom, 4.0);
        s.apply(Control::DeletePreset(0), &caps);
        assert!(s.presets.is_empty());
        s.apply(Control::Viewport(Viewport { zoom: 100.0, cx: f32::NAN, cy: 0.0 }), &caps);
        assert_eq!(s.viewport, Viewport { zoom: 8.0, cx: 0.5, cy: 1.0 / 16.0 });
    }

    #[test]
    fn default_bitrates() {
        assert_eq!(VideoMode::FHD_30.default_bitrate_kbps(), 6220);
        assert_eq!(VideoMode::UHD_30.default_bitrate_kbps(), 24883);
        assert_eq!(VideoMode::HD_30.default_bitrate_kbps(), 2764);
    }
}
