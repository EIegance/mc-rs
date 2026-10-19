//! The custom fog curve (slice VK-FOG, **not vanilla**): fog amount (0 none .. 1 full) against the distance as a share of the fog's far
//! distance (`x = distance / far`), piecewise linear through at most [`MAX_POINTS`] points. The terrain, particle and emulator shaders
//! evaluate it per fragment from [`Curve::pack`]ed uniform data (`fog_curve_amount` in `terrain.wgsl`, `particle.wgsl`, `emu.wgsl`: the
//! same loop as [`Curve::amount`]); the fragment's colour share is `1 - amount`.
//!
//! The client sets the curve once ([`set`]); the emulator's fog mode [`MODE_CURVE`] (a private `glFogi(GL_FOG_MODE, ..)` value the real GL
//! never sees), the terrain's and the particles' `FogMode::Curve` read it ([`current`]) when they build their uniform data. The far
//! distance is the linear fog's `end`.

use std::sync::RwLock;

/// The most points a curve has (the uniform block holds 16 x/y pairs).
pub const MAX_POINTS: usize = 16;
/// The number of floats [`Curve::pack`] gives (x, y per point, as 8 `vec4`).
pub const PACKED_FLOATS: usize = MAX_POINTS * 2;
/// The size in bytes of the packed curve in a uniform block.
pub const PACKED_BYTES: usize = PACKED_FLOATS * 4;
/// The emulator's private `GL_FOG_MODE` value for "linear fog from 0 to `end`, the amount from the curve".
pub const MODE_CURVE: u32 = 0x7F10;

/// A piecewise-linear fog curve: x strictly increasing in 0..=1, y in 0..=1, 2 to [`MAX_POINTS`] points. Before the first point the amount is the
/// first point's, after the last point it is the last point's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    n: usize,
    pts: [[f32; 2]; MAX_POINTS],
}

impl Curve {
    /// The curve through `points`; none when there are fewer than 2 or more than [`MAX_POINTS`], a coordinate is outside 0..=1 (or not a
    /// number) or the x values do not strictly increase.
    pub fn new(points: &[(f32, f32)]) -> Option<Curve> {
        if points.len() < 2 || points.len() > MAX_POINTS {
            return None;
        }
        let mut pts = [[0.0; 2]; MAX_POINTS];
        for (i, &(x, y)) in points.iter().enumerate() {
            if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) || (i > 0 && x <= points[i - 1].0) {
                return None;
            }
            pts[i] = [x, y];
        }
        // padded with the last point: the shader loops over every segment and skips those of no width
        let last = points[points.len() - 1];
        for p in pts.iter_mut().skip(points.len()) {
            *p = [last.0, last.1];
        }
        Some(Curve { n: points.len(), pts })
    }

    /// The points as given.
    pub fn points(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.pts[..self.n].iter().map(|p| (p[0], p[1]))
    }

    /// The fog amount at `x` (a share of the far distance): the shader's loop, line by line.
    pub fn amount(&self, x: f32) -> f32 {
        let mut y = self.pts[0][1];
        for seg in self.pts.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            if x >= a[0] && b[0] > a[0] {
                let t = ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
                y = a[1] * (1.0 - t) + b[1] * t;
            }
        }
        y
    }

    /// The share of the unfogged colour at `x`: `1 - amount`.
    pub fn factor(&self, x: f32) -> f32 {
        1.0 - self.amount(x)
    }

    /// The uniform data: x, y of each of the [`MAX_POINTS`] points (the last point repeated after the real ones).
    pub fn pack(&self) -> [f32; PACKED_FLOATS] {
        let mut out = [0.0; PACKED_FLOATS];
        for (i, p) in self.pts.iter().enumerate() {
            out[i * 2] = p[0];
            out[i * 2 + 1] = p[1];
        }
        out
    }

    /// [`Curve::pack`] as the bytes of the uniform block.
    pub fn pack_bytes(&self) -> [u8; PACKED_BYTES] {
        let mut out = [0u8; PACKED_BYTES];
        for (i, v) in self.pack().iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

impl Default for Curve {
    /// Vanilla's linear fog: none up to a quarter of the far distance, full at it.
    fn default() -> Curve {
        Curve::new(&[(0.25, 0.0), (1.0, 1.0)]).expect("a valid curve")
    }
}

static CURRENT: RwLock<Option<Curve>> = RwLock::new(None);

/// Sets the curve the curve fog mode uses (`None`: [`Curve::default`]).
pub fn set(curve: Option<Curve>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = curve;
}

/// The curve the curve fog mode uses.
pub fn current() -> Curve {
    CURRENT.read().unwrap_or_else(|e| e.into_inner()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn the_amount_is_piecewise_linear_and_flat_outside_the_points() {
        let c = Curve::new(&[(0.2, 0.0), (0.6, 0.5), (1.0, 1.0)]).unwrap();
        // before the first point: its value
        assert_eq!(c.amount(0.0), 0.0);
        assert_eq!(c.amount(0.2), 0.0);
        assert!(close(c.amount(0.4), 0.25));
        assert!(close(c.amount(0.6), 0.5));
        assert!(close(c.amount(0.8), 0.75));
        assert!(close(c.amount(1.0), 1.0));
        // after the last point: its value
        assert_eq!(c.amount(7.0), 1.0);
        assert!(close(c.factor(0.4), 0.75));
    }

    #[test]
    fn a_flat_start_and_a_short_end_hold_their_values() {
        let c = Curve::new(&[(0.1, 0.3), (0.5, 0.3), (0.9, 0.8)]).unwrap();
        assert_eq!(c.amount(0.0), 0.3);
        assert!(close(c.amount(0.3), 0.3));
        assert!(close(c.amount(0.7), 0.55));
        // the last point at x < 1 keeps its amount to the far distance
        assert_eq!(c.amount(1.0), 0.8);
    }

    #[test]
    fn a_curve_needs_two_to_sixteen_ordered_points_in_range() {
        assert!(Curve::new(&[]).is_none());
        assert!(Curve::new(&[(0.0, 0.0)]).is_none());
        assert!(Curve::new(&[(0.0, 0.0), (1.0, 1.0)]).is_some());
        // x must strictly increase
        assert!(Curve::new(&[(0.5, 0.0), (0.5, 1.0)]).is_none());
        assert!(Curve::new(&[(0.6, 0.0), (0.5, 1.0)]).is_none());
        // 0..=1 and not NaN
        assert!(Curve::new(&[(0.0, 0.0), (1.1, 1.0)]).is_none());
        assert!(Curve::new(&[(-0.1, 0.0), (1.0, 1.0)]).is_none());
        assert!(Curve::new(&[(0.0, 1.5), (1.0, 1.0)]).is_none());
        assert!(Curve::new(&[(0.0, f32::NAN), (1.0, 1.0)]).is_none());
        // the most
        let many: Vec<(f32, f32)> = (0..MAX_POINTS).map(|i| (i as f32 / 15.0, 0.5)).collect();
        assert!(Curve::new(&many).is_some());
        let too_many: Vec<(f32, f32)> = (0..=MAX_POINTS).map(|i| (i as f32 / 16.0, 0.5)).collect();
        assert!(Curve::new(&too_many).is_none());
    }

    #[test]
    fn the_packed_data_repeats_the_last_point() {
        let c = Curve::new(&[(0.0, 0.1), (0.5, 0.2), (1.0, 0.9)]).unwrap();
        let p = c.pack();
        assert_eq!(&p[..6], &[0.0, 0.1, 0.5, 0.2, 1.0, 0.9]);
        for i in 3..MAX_POINTS {
            assert_eq!((p[i * 2], p[i * 2 + 1]), (1.0, 0.9), "{i}");
        }
        assert_eq!(c.pack_bytes().len(), 128);
        assert_eq!(f32::from_le_bytes(c.pack_bytes()[8..12].try_into().unwrap()), 0.5);
    }

    #[test]
    fn the_default_curve_is_vanillas_linear_fog() {
        let c = Curve::default();
        // (end - d) / (end - start) with start = end / 4
        for x in [0.0f32, 0.25, 0.4, 0.75, 1.0] {
            let vanilla = ((1.0 - x) / (1.0 - 0.25)).clamp(0.0, 1.0);
            assert!(close(c.factor(x), vanilla), "{x}");
        }
    }

    #[test]
    fn the_current_curve_is_set_and_reset() {
        // (the only test that touches the global)
        let c = Curve::new(&[(0.0, 0.0), (1.0, 0.5)]).unwrap();
        set(Some(c));
        assert_eq!(current(), c);
        set(None);
        assert_eq!(current(), Curve::default());
    }
}
