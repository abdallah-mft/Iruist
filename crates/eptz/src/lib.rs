//! Electronic PTZ: maps gestures to [`Viewport`] changes and computes crop
//! rectangles, with critically damped smoothing so motion looks like a
//! motorized gimbal rather than jumping.
//!
//! Output pipeline order: `source -> crop(viewport) -> rotate(cw) -> mirror -> flip`.
//! Gesture deltas arrive in output/view space and are mapped back here.

pub use iruist_proto::camera::{MAX_EPTZ_ZOOM, Rotation, Viewport};

/// Rectangle normalized to the source frame (0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Pixel crop rectangle, even-aligned for 4:2:0 chroma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub fn crop_rect(v: Viewport) -> Rect {
    let v = v.clamped();
    let s = 1.0 / v.zoom;
    Rect { x: v.cx - s / 2.0, y: v.cy - s / 2.0, w: s, h: s }
}

pub fn crop_rect_px(v: Viewport, src_w: u32, src_h: u32) -> PixelRect {
    let r = crop_rect(v);
    let even = |x: f32| (x.round() as u32) & !1;
    let w = even(r.w * src_w as f32).clamp(2, src_w & !1);
    let h = even(r.h * src_h as f32).clamp(2, src_h & !1);
    let x = even(r.x * src_w as f32).min(src_w.saturating_sub(w) & !1);
    let y = even(r.y * src_h as f32).min(src_h.saturating_sub(h) & !1);
    PixelRect { x, y, w, h }
}

/// How the output is transformed after cropping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orientation {
    pub rotation: Rotation,
    pub mirror: bool,
    pub flip: bool,
}

impl Orientation {
    /// Map a vector from output space back to source space.
    pub fn to_source(self, mut ox: f32, mut oy: f32) -> (f32, f32) {
        if self.flip {
            oy = -oy;
        }
        if self.mirror {
            ox = -ox;
        }
        match self.rotation {
            Rotation::R0 => (ox, oy),
            // cw 90: out = (-sy, sx)
            Rotation::R90 => (oy, -ox),
            Rotation::R180 => (-ox, -oy),
            // cw 270: out = (sy, -sx)
            Rotation::R270 => (-oy, ox),
        }
    }

    /// Output aspect swaps for 90/270.
    pub fn swaps_axes(self) -> bool {
        matches!(self.rotation, Rotation::R90 | Rotation::R270)
    }
}

/// Drag of `(dx, dy)` view pixels on a view of `view_w x view_h` showing the
/// output. Content follows the finger (like dragging a map).
pub fn drag(v: Viewport, dx: f32, dy: f32, view_w: f32, view_h: f32, o: Orientation) -> Viewport {
    if view_w <= 0.0 || view_h <= 0.0 {
        return v;
    }
    let (sx, sy) = o.to_source(dx / view_w, dy / view_h);
    let v = v.clamped();
    Viewport { cx: v.cx - sx / v.zoom, cy: v.cy - sy / v.zoom, ..v }.clamped()
}

/// Zoom by `factor` keeping the point under `(ax, ay)` (view fractions 0..1) fixed.
pub fn zoom_at(v: Viewport, factor: f32, ax: f32, ay: f32, o: Orientation) -> Viewport {
    let v = v.clamped();
    let (ox, oy) = o.to_source(ax - 0.5, ay - 0.5);
    let anchor_x = v.cx + ox / v.zoom;
    let anchor_y = v.cy + oy / v.zoom;
    let z2 = (v.zoom * factor).clamp(1.0, MAX_EPTZ_ZOOM);
    Viewport { zoom: z2, cx: anchor_x - ox / z2, cy: anchor_y - oy / z2 }.clamped()
}

/// Convert a pixel drag into the normalized `Control::Pan` delta the phone applies.
pub fn drag_delta(v: Viewport, dx: f32, dy: f32, view_w: f32, view_h: f32, o: Orientation) -> (f32, f32) {
    let before = v.clamped();
    let after = drag(before, dx, dy, view_w, view_h, o);
    (after.cx - before.cx, after.cy - before.cy)
}

/// Critically damped spring smoothing of a viewport toward a target.
/// Zoom is smoothed in log space so 1x->2x feels like 4x->8x.
#[derive(Debug, Clone)]
pub struct Smoother {
    current: [f32; 3],
    velocity: [f32; 3],
    target: [f32; 3],
    /// Approximate time to reach the target, seconds.
    pub smooth_time: f32,
}

fn to_arr(v: Viewport) -> [f32; 3] {
    let v = v.clamped();
    [v.zoom.ln(), v.cx, v.cy]
}

fn from_arr(a: [f32; 3]) -> Viewport {
    Viewport { zoom: a[0].exp(), cx: a[1], cy: a[2] }.clamped()
}

impl Smoother {
    pub fn new(v: Viewport, smooth_time: f32) -> Self {
        let a = to_arr(v);
        Self { current: a, velocity: [0.0; 3], target: a, smooth_time }
    }

    pub fn set_target(&mut self, v: Viewport) {
        self.target = to_arr(v);
    }

    /// Jump without animation (e.g. while the finger is down, follow 1:1).
    pub fn snap(&mut self, v: Viewport) {
        self.current = to_arr(v);
        self.target = self.current;
        self.velocity = [0.0; 3];
    }

    pub fn target(&self) -> Viewport {
        from_arr(self.target)
    }

    pub fn current(&self) -> Viewport {
        from_arr(self.current)
    }

    pub fn is_settled(&self) -> bool {
        (0..3).all(|i| (self.current[i] - self.target[i]).abs() < 1e-4 && self.velocity[i].abs() < 1e-3)
    }

    /// Advance by `dt` seconds and return the current viewport.
    pub fn step(&mut self, dt: f32) -> Viewport {
        let st = self.smooth_time.max(1e-4);
        let omega = 2.0 / st;
        let x = omega * dt.max(0.0);
        // Stable polynomial approximation of exp(-x) (Game Programming Gems 4).
        let exp = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        for i in 0..3 {
            let change = self.current[i] - self.target[i];
            let temp = (self.velocity[i] + omega * change) * dt;
            self.velocity[i] = (self.velocity[i] - omega * temp) * exp;
            let mut next = self.target[i] + (change + temp) * exp;
            // Prevent overshoot.
            if (self.target[i] - self.current[i] > 0.0) == (next > self.target[i]) {
                next = self.target[i];
                self.velocity[i] = 0.0;
            }
            self.current[i] = next;
        }
        if self.is_settled() {
            self.current = self.target;
        }
        // Keep the internal state inside legal bounds.
        self.current = to_arr(from_arr(self.current));
        self.current()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: Orientation = Orientation { rotation: Rotation::R0, mirror: false, flip: false };

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn crop_full_and_zoomed() {
        assert_eq!(crop_rect(Viewport::default()), Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        let r = crop_rect(Viewport { zoom: 2.0, cx: 0.5, cy: 0.5 });
        assert_eq!(r, Rect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 });
        let p = crop_rect_px(Viewport { zoom: 8.0, cx: 1.0, cy: 1.0 }, 1920, 1080);
        assert_eq!(p.w, 240);
        assert_eq!(p.h, 134);
        assert!(p.x + p.w <= 1920 && p.y + p.h <= 1080);
        assert_eq!(p.x % 2, 0);
        assert_eq!(crop_rect_px(Viewport::default(), 1920, 1080), PixelRect { x: 0, y: 0, w: 1920, h: 1080 });
    }

    #[test]
    fn drag_content_follows_finger() {
        let v = Viewport { zoom: 2.0, cx: 0.5, cy: 0.5 };
        // Drag right by a quarter view -> view moves left in source.
        let d = drag(v, 250.0, 0.0, 1000.0, 500.0, ID);
        assert!(approx(d.cx, 0.375), "{d:?}");
        assert!(approx(d.cy, 0.5));
        // Mirrored: same drag moves the other way.
        let m = Orientation { mirror: true, ..ID };
        assert!(approx(drag(v, 250.0, 0.0, 1000.0, 500.0, m).cx, 0.625));
        // Rotated 90 cw: dragging right on screen is dragging "up" in source.
        let r = Orientation { rotation: Rotation::R90, ..ID };
        let d = drag(v, 250.0, 0.0, 1000.0, 500.0, r);
        assert!(approx(d.cx, 0.5) && approx(d.cy, 0.625), "{d:?}");
        // No movement at 1x.
        assert_eq!(drag(Viewport::default(), 500.0, 500.0, 1000.0, 1000.0, ID), Viewport::default());
    }

    #[test]
    fn rotation_inverse_consistent() {
        for rot in [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270] {
            let o = Orientation { rotation: rot, ..ID };
            let (x, y) = o.to_source(0.3, -0.2);
            assert!(approx((x * x + y * y).sqrt(), (0.09f32 + 0.04).sqrt()));
        }
    }

    #[test]
    fn zoom_keeps_anchor() {
        let v = Viewport::default();
        // Zoom 2x on top-left quadrant center.
        let z = zoom_at(v, 2.0, 0.25, 0.25, ID);
        assert!(approx(z.zoom, 2.0));
        assert!(approx(z.cx, 0.375) && approx(z.cy, 0.375), "{z:?}");
        // Clamped at 8x.
        assert!(approx(zoom_at(z, 100.0, 0.5, 0.5, ID).zoom, 8.0));
        // Zooming out fully recenters.
        assert_eq!(zoom_at(z, 0.01, 0.9, 0.9, ID), Viewport::default());
    }

    #[test]
    fn smoother_converges_without_overshoot() {
        let mut s = Smoother::new(Viewport::default(), 0.15);
        let target = Viewport { zoom: 4.0, cx: 0.8, cy: 0.3 };
        s.set_target(target);
        let mut prev_zoom = 1.0;
        for _ in 0..120 {
            let v = s.step(1.0 / 60.0);
            assert!(v.zoom >= prev_zoom - 1e-5 && v.zoom <= 4.0 + 1e-4);
            prev_zoom = v.zoom;
        }
        let c = s.current();
        assert!(approx(c.zoom, 4.0) && approx(c.cx, 0.8) && approx(c.cy, 0.3), "{c:?}");
        assert!(s.is_settled());
    }
}
