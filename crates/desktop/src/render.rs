//! YUV420 -> BGR with ePTZ crop, rotation, mirror and flip in one pass.

use iruist_eptz::{Orientation, Rotation, Viewport};
use rayon::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub viewport: Viewport,
    pub orientation: Orientation,
}

impl Default for View {
    fn default() -> Self {
        Self { viewport: Viewport::default(), orientation: Orientation::default() }
    }
}

pub struct Yuv<'a> {
    pub w: usize,
    pub h: usize,
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub sy: usize,
    pub suv: usize,
}

#[inline(always)]
fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Render into `out` (top-down BGR, `ow*oh*3`). Fills the output ("cover").
pub fn render_bgr(src: &Yuv, view: View, out: &mut [u8], ow: usize, oh: usize) {
    let v = view.viewport.clamped();
    let (w, h) = (src.w as f32, src.h as f32);
    let (cw, ch) = (w / v.zoom, h / v.zoom);
    let (ccx, ccy) = (v.cx * w, v.cy * h);
    let o = view.orientation;
    let (ax, ay) = if o.swaps_axes() { (ch, cw) } else { (cw, ch) };
    let k = (ax / ow as f32).min(ay / oh as f32);
    // Linear map: output offset -> source offset.
    let (bxx, bxy) = o.to_source(k, 0.0);
    let (byx, byy) = o.to_source(0.0, k);
    let x0 = -(ow as f32) / 2.0 + 0.5;
    let maxx = w - 1.0;
    let maxy = h - 1.0;
    // BT.709 limited range, 16.16 fixed point.
    out.par_chunks_mut(ow * 3).enumerate().for_each(|(oy, row)| {
        let py = oy as f32 - oh as f32 / 2.0 + 0.5;
        let mut sx = ccx + x0 * bxx + py * byx;
        let mut sy = ccy + x0 * bxy + py * byy;
        for px in row.chunks_exact_mut(3) {
            let fx = sx.clamp(0.0, maxx);
            let fy = sy.clamp(0.0, maxy);
            let ix = fx as usize;
            let iy = fy as usize;
            let ix1 = (ix + 1).min(src.w - 1);
            let iy1 = (iy + 1).min(src.h - 1);
            let ax = ((fx - ix as f32) * 256.0) as i32;
            let ay = ((fy - iy as f32) * 256.0) as i32;
            let p = |x: usize, y: usize| src.y[y * src.sy + x] as i32;
            let top = p(ix, iy) * (256 - ax) + p(ix1, iy) * ax;
            let bot = p(ix, iy1) * (256 - ax) + p(ix1, iy1) * ax;
            let yy = (top * (256 - ay) + bot * ay) >> 16;
            let ci = (iy / 2) * src.suv + ix / 2;
            let cb = src.u[ci] as i32 - 128;
            let cr = src.v[ci] as i32 - 128;
            let c = (yy - 16) * 76309;
            px[2] = clamp8((c + 117489 * cr + 32768) >> 16);
            px[1] = clamp8((c - 13975 * cb - 34925 * cr + 32768) >> 16);
            px[0] = clamp8((c + 138438 * cb + 32768) >> 16);
            sx += bxx;
            sy += bxy;
        }
    });
}

pub fn parse_rotation(deg: i64) -> Rotation {
    match deg.rem_euclid(360) {
        90 => Rotation::R90,
        180 => Rotation::R180,
        270 => Rotation::R270,
        _ => Rotation::R0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: usize, h: usize) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let y = (0..w * h).map(|i| (16 + (i % w) * 219 / (w - 1)) as u8).collect();
        (y, vec![128; w * h / 4], vec![128; w * h / 4])
    }

    #[test]
    fn identity_and_mirror() {
        let (w, h) = (64, 36);
        let (y, u, v) = gradient(w, h);
        let src = Yuv { w, h, y: &y, u: &u, v: &v, sy: w, suv: w / 2 };
        let mut out = vec![0u8; w * h * 3];
        render_bgr(&src, View::default(), &mut out, w, h);
        assert!(out[0] < 10, "left is black: {}", out[0]);
        assert!(out[(w - 1) * 3] > 245, "right is white");
        let view = View { orientation: Orientation { mirror: true, ..Default::default() }, ..Default::default() };
        render_bgr(&src, view, &mut out, w, h);
        assert!(out[0] > 245 && out[(w - 1) * 3] < 10, "mirrored");
        // 8x zoom at left edge stays dark.
        let view = View { viewport: Viewport { zoom: 8.0, cx: 0.0, cy: 0.5 }, ..Default::default() };
        render_bgr(&src, view, &mut out, w, h);
        assert!(out[(w - 1) * 3] < 50);
    }
}
