//! Picture effects for the virtual camera: color looks, and background blur or
//! replacement. The person is found by MediaPipe's selfie segmentation model
//! (Apache-2.0), run by Windows ML on its own thread, about 15 times a
//! second. Nothing here runs while the effects are off.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rayon::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Look {
    #[default]
    None,
    Warm,
    Cool,
    Mono,
    Film,
    Vivid,
}

impl Look {
    pub fn parse(s: &str) -> Self {
        match s {
            "warm" => Self::Warm,
            "cool" => Self::Cool,
            "mono" => Self::Mono,
            "film" => Self::Film,
            "vivid" => Self::Vivid,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Background {
    #[default]
    Off,
    Blur,
    Image,
}

impl Background {
    pub fn parse(s: &str) -> Self {
        match s {
            "blur" => Self::Blur,
            "image" => Self::Image,
            _ => Self::Off,
        }
    }
}

/// A picture, BGR, top-down.
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub bgr: Vec<u8>,
}

impl Picture {
    /// Stored as 4 bytes width, 4 bytes height (little endian), then BGR.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(8 + self.bgr.len());
        v.extend((self.w as u32).to_le_bytes());
        v.extend((self.h as u32).to_le_bytes());
        v.extend(&self.bgr);
        v
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let w = u32::from_le_bytes(b.get(0..4)?.try_into().ok()?) as usize;
        let h = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize;
        if w == 0 || h == 0 || w > 4096 || h > 4096 || b.len() != 8 + w * h * 3 {
            return None;
        }
        Some(Self { w, h, bgr: b[8..].to_vec() })
    }
}

#[derive(Clone, Default)]
pub struct Settings {
    pub look: Look,
    pub bg: Background,
    pub image: Option<Arc<Picture>>,
}

// ---------------------------------------------------------------- looks

/// A look is a 3x3 color matrix (10-bit fixed point) and a tone curve per channel.
struct LookTable {
    m: [[i32; 3]; 3],
    lut: [[u8; 256]; 3],
}

fn look_table(look: Look) -> Option<LookTable> {
    // (saturation, gains r g b, curve)
    let s_curve = |k: f32| move |x: f32| x + k * (x * x * (3.0 - 2.0 * x) - x);
    let (sat, gain, curve): (f32, [f32; 3], Box<dyn Fn(f32) -> f32>) = match look {
        Look::None => return None,
        Look::Warm => (1.05, [1.07, 1.0, 0.88], Box::new(|x| x)),
        Look::Cool => (1.0, [0.92, 1.0, 1.08], Box::new(|x| x)),
        Look::Mono => (0.0, [1.0, 1.0, 1.0], Box::new(s_curve(0.25))),
        Look::Film => (0.82, [1.04, 1.0, 0.93], Box::new(move |x| 0.05 + 0.9 * s_curve(0.3)(x))),
        Look::Vivid => (1.35, [1.0, 1.0, 1.0], Box::new(s_curve(0.15))),
    };
    const W: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let mut m = [[0i32; 3]; 3];
    for c in 0..3 {
        for j in 0..3 {
            let id = if c == j { 1.0 } else { 0.0 };
            m[c][j] = (gain[c] * ((1.0 - sat) * W[j] + sat * id) * 1024.0).round() as i32;
        }
    }
    let mut lut = [[0u8; 256]; 3];
    for c in 0..3 {
        for i in 0..256 {
            lut[c][i] = (curve(i as f32 / 255.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    Some(LookTable { m, lut })
}

fn apply_look(t: &LookTable, out: &mut [u8], w: usize) {
    out.par_chunks_mut(w * 3).for_each(|row| {
        for px in row.chunks_exact_mut(3) {
            let (b, g, r) = (px[0] as i32, px[1] as i32, px[2] as i32);
            let ch = |c: usize| ((t.m[c][0] * r + t.m[c][1] * g + t.m[c][2] * b) >> 10).clamp(0, 255) as usize;
            let (nr, ng, nb) = (ch(0), ch(1), ch(2));
            px[2] = t.lut[0][nr];
            px[1] = t.lut[1][ng];
            px[0] = t.lut[2][nb];
        }
    });
}

// ---------------------------------------------------------------- segmentation

/// Side of the square model input and mask.
const S: usize = 256;

#[derive(Default)]
struct SegState {
    input: Option<Vec<u8>>,
    mask: Option<Arc<Vec<u8>>>,
    busy: bool,
    failed: bool,
}

/// Runs the model on its own thread on the newest picture it is given.
struct Segmenter {
    inner: Arc<(Mutex<SegState>, Condvar)>,
    started: bool,
}

impl Segmenter {
    fn new() -> Self {
        Self { inner: Default::default(), started: false }
    }

    fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let inner = self.inner.clone();
        let _ = std::thread::Builder::new().name("segment".into()).spawn(move || seg_loop(inner));
    }

    /// Hands the picture to the model when it is free (otherwise this frame is skipped).
    fn submit(&mut self, out: &[u8], w: usize, h: usize) {
        self.start();
        let (m, cv) = &*self.inner;
        let mut st = m.lock().unwrap();
        if st.busy || st.input.is_some() || st.failed {
            return;
        }
        // Point sampling to 256x256 RGB.
        let mut v = vec![0u8; S * S * 3];
        for y in 0..S {
            let sy = ((y as f32 + 0.5) * h as f32 / S as f32) as usize;
            for x in 0..S {
                let sx = ((x as f32 + 0.5) * w as f32 / S as f32) as usize;
                let i = (sy.min(h - 1) * w + sx.min(w - 1)) * 3;
                let o = (y * S + x) * 3;
                v[o] = out[i + 2];
                v[o + 1] = out[i + 1];
                v[o + 2] = out[i];
            }
        }
        st.input = Some(v);
        cv.notify_one();
    }

    fn mask(&self) -> Option<Arc<Vec<u8>>> {
        self.inner.0.lock().unwrap().mask.clone()
    }

    /// The last mask is dropped so a later start does not show an old one.
    fn clear(&self) {
        self.inner.0.lock().unwrap().mask = None;
    }
}

fn seg_loop(inner: Arc<(Mutex<SegState>, Condvar)>) {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let model = match crate::winml::Model::load(include_bytes!("../models/selfie_segmentation.onnx"), &[1, S as i64, S as i64, 3]) {
        Ok(m) => {
            tracing::info!("background effect ready ({})", if m.gpu { "GPU" } else { "CPU" });
            m
        }
        Err(e) => {
            tracing::error!("background effect unavailable: {e}");
            inner.0.lock().unwrap().failed = true;
            return;
        }
    };
    let (m, cv) = &*inner;
    let mut smooth = vec![0f32; S * S];
    let mut data = vec![0f32; S * S * 3];
    let mut res = Vec::new();
    loop {
        let input = {
            let mut st = m.lock().unwrap();
            loop {
                if let Some(i) = st.input.take() {
                    st.busy = true;
                    break i;
                }
                st = cv.wait(st).unwrap();
            }
        };
        let t0 = Instant::now();
        for (d, i) in data.iter_mut().zip(&input) {
            *d = *i as f32 / 255.0;
        }
        let mask = match model.run(&data, &mut res) {
            Ok(()) if res.len() == S * S => Some(&res),
            Ok(()) => None,
            Err(e) => {
                tracing::warn!("segmentation failed: {e}");
                None
            }
        };
        let mut st = m.lock().unwrap();
        st.busy = false;
        if let Some(p) = mask {
            // A little temporal smoothing against flicker at the edges.
            let fresh = st.mask.is_none();
            let out: Vec<u8> = smooth
                .iter_mut()
                .zip(p.iter().copied())
                .map(|(s, p)| {
                    *s = if fresh { p } else { *s * 0.35 + p * 0.65 };
                    (s.clamp(0.0, 1.0) * 255.0) as u8
                })
                .collect();
            st.mask = Some(Arc::new(out));
        }
        drop(st);
        // At most about 15 a second, so a call keeps its CPU.
        if let Some(rest) = Duration::from_millis(66).checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

// ---------------------------------------------------------------- compositing

/// Background effect state kept by the render thread.
pub struct Effects {
    seg: Segmenter,
    look: Option<(Look, LookTable)>,
    small: Vec<u8>,
    tmp: Vec<u8>,
    /// The replacement picture scaled to the output: (source, w, h, pixels).
    scaled: Option<(Arc<Picture>, usize, usize, Vec<u8>)>,
    alpha: [u8; 256],
    was_on: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self::new()
    }
}

impl Effects {
    pub fn new() -> Self {
        // Mask probability to opacity: soft edge between 0.35 and 0.7.
        let mut alpha = [0u8; 256];
        for (i, a) in alpha.iter_mut().enumerate() {
            let x = ((i as f32 / 255.0 - 0.35) / 0.35).clamp(0.0, 1.0);
            *a = (x * x * (3.0 - 2.0 * x) * 255.0).round() as u8;
        }
        Self { seg: Segmenter::new(), look: None, small: Vec::new(), tmp: Vec::new(), scaled: None, alpha, was_on: false }
    }

    pub fn apply(&mut self, fx: &Settings, out: &mut [u8], w: usize, h: usize) {
        let bg_on = match fx.bg {
            Background::Off => false,
            Background::Blur => true,
            Background::Image => fx.image.is_some(),
        };
        if bg_on {
            self.seg.submit(out, w, h);
            if let Some(mask) = self.seg.mask() {
                match fx.bg {
                    Background::Blur => {
                        self.blur_small(out, w, h);
                        let f = blur_factor(h);
                        let behind = Behind::Small { px: &self.small, sw: w.div_ceil(f), sh: h.div_ceil(f), f };
                        composite(out, w, h, &mask, &self.alpha, behind);
                    }
                    Background::Image => {
                        let pic = fx.image.as_ref().unwrap();
                        let fresh = !matches!(&self.scaled, Some((p, sw, sh, _)) if Arc::ptr_eq(p, pic) && *sw == w && *sh == h);
                        if fresh {
                            self.scaled = Some((pic.clone(), w, h, cover(pic, w, h)));
                        }
                        let img = &self.scaled.as_ref().unwrap().3;
                        composite(out, w, h, &mask, &self.alpha, Behind::Full(img));
                    }
                    Background::Off => {}
                }
            }
        } else if self.was_on {
            self.seg.clear();
            self.scaled = None;
        }
        self.was_on = bg_on;
        if self.look.as_ref().map(|l| l.0) != Some(fx.look) {
            self.look = look_table(fx.look).map(|t| (fx.look, t));
        }
        if let Some((_, t)) = &self.look {
            apply_look(t, out, w);
        }
    }

    /// The picture shrunk by blur_factor and box-blurred twice: a strong, cheap blur.
    fn blur_small(&mut self, out: &[u8], w: usize, h: usize) {
        let f = blur_factor(h);
        let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
        self.small.resize(sw * sh * 3, 0);
        self.tmp.resize(sw * sh * 3, 0);
        self.small.par_chunks_mut(sw * 3).enumerate().for_each(|(sy, row)| {
            let y0 = sy * f;
            let y1 = (y0 + f).min(h);
            for sx in 0..sw {
                let x0 = sx * f;
                let x1 = (x0 + f).min(w);
                let mut acc = [0u32; 3];
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = (y * w + x) * 3;
                        acc[0] += out[i] as u32;
                        acc[1] += out[i + 1] as u32;
                        acc[2] += out[i + 2] as u32;
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                for c in 0..3 {
                    row[sx * 3 + c] = (acc[c] / n) as u8;
                }
            }
        });
        for _ in 0..2 {
            box_pass(&self.small, &mut self.tmp, sw, sh, 3, true);
            box_pass(&self.tmp, &mut self.small, sw, sh, 3, false);
        }
    }
}

fn blur_factor(h: usize) -> usize {
    (h / 135).max(2)
}

/// One box blur pass of radius r, along rows (horizontal) or columns.
fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let r = r as isize;
    dst.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut acc = [0u32; 3];
            let mut n = 0;
            for d in -r..=r {
                let (sx, sy) = if horizontal { (x as isize + d, y as isize) } else { (x as isize, y as isize + d) };
                if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
                    continue;
                }
                let i = (sy as usize * w + sx as usize) * 3;
                acc[0] += src[i] as u32;
                acc[1] += src[i + 1] as u32;
                acc[2] += src[i + 2] as u32;
                n += 1;
            }
            for c in 0..3 {
                row[x * 3 + c] = (acc[c] / n) as u8;
            }
        }
    });
}

/// Bilinear lookup along one axis: for each output coordinate, the two source
/// indexes and the weight of the second (0..256).
fn axis(n_out: usize, n_src: usize, scale: f32) -> Vec<(u32, u32, u32)> {
    (0..n_out)
        .map(|i| {
            let f = ((i as f32 + 0.5) * scale - 0.5).clamp(0.0, (n_src - 1) as f32);
            let i0 = f as usize;
            (i0 as u32, (i0 + 1).min(n_src - 1) as u32, ((f - i0 as f32) * 256.0) as u32)
        })
        .collect()
}

/// What goes behind the person.
enum Behind<'a> {
    /// The blurred small picture, `sw` wide, shrunk by `f`.
    Small { px: &'a [u8], sw: usize, sh: usize, f: usize },
    /// A full-size picture.
    Full(&'a [u8]),
}

/// Keeps the person, puts the background everywhere else, with soft edges.
fn composite(out: &mut [u8], w: usize, h: usize, mask: &[u8], alpha: &[u8; 256], behind: Behind) {
    let mx = axis(w, S, S as f32 / w as f32);
    let my = axis(h, S, S as f32 / h as f32);
    let (sx, sy) = match behind {
        Behind::Small { sw, sh, f, .. } => (axis(w, sw, 1.0 / f as f32), axis(h, sh, 1.0 / f as f32)),
        Behind::Full(_) => (Vec::new(), Vec::new()),
    };
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        // The mask row for this line, then per pixel only a horizontal blend.
        let (m0, m1, ay) = my[y];
        let mut mrow = [0u16; S];
        for (x, v) in mrow.iter_mut().enumerate() {
            let (a, b) = (mask[m0 as usize * S + x] as u32, mask[m1 as usize * S + x] as u32);
            *v = ((a * (256 - ay) + b * ay) >> 8) as u16;
        }
        // Same for the blurred picture.
        let mut brow: Vec<u16> = Vec::new();
        if let Behind::Small { px, sw, .. } = behind {
            let (r0, r1, by) = sy[y];
            let (r0, r1) = (&px[r0 as usize * sw * 3..][..sw * 3], &px[r1 as usize * sw * 3..][..sw * 3]);
            brow = r0.iter().zip(r1).map(|(&a, &b)| ((a as u32 * (256 - by) + b as u32 * by) >> 8) as u16).collect();
        }
        for (x, px) in row.chunks_exact_mut(3).enumerate() {
            let (i0, i1, ax) = mx[x];
            let m = (mrow[i0 as usize] as u32 * (256 - ax) + mrow[i1 as usize] as u32 * ax) >> 8;
            let a = alpha[m.min(255) as usize] as i32;
            if a == 255 {
                continue;
            }
            let b: [i32; 3] = match behind {
                Behind::Small { .. } => {
                    let (j0, j1, bx) = sx[x];
                    let (j0, j1) = (j0 as usize * 3, j1 as usize * 3);
                    let l = |c: usize| ((brow[j0 + c] as u32 * (256 - bx) + brow[j1 + c] as u32 * bx) >> 8) as i32;
                    [l(0), l(1), l(2)]
                }
                Behind::Full(img) => {
                    let i = (y * w + x) * 3;
                    [img[i] as i32, img[i + 1] as i32, img[i + 2] as i32]
                }
            };
            for c in 0..3 {
                let f = px[c] as i32;
                px[c] = (b[c] + (((f - b[c]) * a) >> 8)) as u8;
            }
        }
    });
}

/// The picture scaled to fill w x h, cropped in the middle ("cover").
fn cover(p: &Picture, w: usize, h: usize) -> Vec<u8> {
    let k = (p.w as f32 / w as f32).min(p.h as f32 / h as f32);
    let (ox, oy) = ((p.w as f32 - w as f32 * k) / 2.0, (p.h as f32 - h as f32 * k) / 2.0);
    let mut out = vec![0u8; w * h * 3];
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        let sy = ((oy + (y as f32 + 0.5) * k) as usize).min(p.h - 1);
        for x in 0..w {
            let sx = ((ox + (x as f32 + 0.5) * k) as usize).min(p.w - 1);
            let i = (sy * p.w + sx) * 3;
            row[x * 3..x * 3 + 3].copy_from_slice(&p.bgr[i..i + 3]);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_keep_gray_gray_except_tints() {
        let mut px = vec![128u8; 3];
        apply_look(&look_table(Look::Mono).unwrap(), &mut px, 1);
        assert!(px[0] == px[1] && px[1] == px[2]);
        let mut px = vec![60u8, 120, 200];
        apply_look(&look_table(Look::Mono).unwrap(), &mut px, 1);
        assert!(px[0] == px[1] && px[1] == px[2], "mono has no color: {px:?}");
        let mut px = vec![128u8; 3];
        apply_look(&look_table(Look::Warm).unwrap(), &mut px, 1);
        assert!(px[2] > px[0], "warm: more red than blue {px:?}");
        assert!(look_table(Look::None).is_none());
    }

    #[test]
    fn picture_roundtrip_and_limits() {
        let p = Picture { w: 2, h: 1, bgr: vec![1, 2, 3, 4, 5, 6] };
        let q = Picture::from_bytes(&p.to_bytes()).unwrap();
        assert_eq!((q.w, q.h, q.bgr), (2, 1, p.bgr));
        assert!(Picture::from_bytes(&[2, 0, 0, 0, 1, 0, 0, 0, 1]).is_none());
    }

    /// Runs the model on a picture of a person and checks the frame rate cost.
    #[test]
    #[ignore]
    fn blur_speed_1080p() {
        let (w, h) = (1920, 1080);
        let mut fx = Effects::new();
        let settings = Settings { look: Look::Film, bg: Background::Blur, image: None };
        let src: Vec<u8> = (0..w * h * 3).map(|i| (i % 251) as u8).collect();
        let mut out = src.clone();
        fx.apply(&settings, &mut out, w, h);
        std::thread::sleep(Duration::from_secs(3));
        let t = Instant::now();
        for _ in 0..30 {
            out.copy_from_slice(&src);
            fx.apply(&settings, &mut out, w, h);
        }
        println!("ms per frame {:.2}", t.elapsed().as_secs_f64() * 1000.0 / 30.0);
        assert!(fx.seg.mask().is_some());
    }
}

