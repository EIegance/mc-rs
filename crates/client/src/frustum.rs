//! `Frustum` + `FrustumData.contains` + `FrustumCuller`: the six clip planes from the GL projection and model-view matrices
//! (as the original reads them back from the pipeline), and the box test, with the original's `float` arithmetic.

/// How a box lies against the six planes (SOD-19): decided with a margin, so `Inside` and `Outside` hold for every box within it
/// whatever the rounding of [`Frustum::contains`]' `f64` sums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Every corner is in front of every plane: [`Frustum::contains`] is true for the box and for each box inside it.
    Inside,
    /// All corners are behind one plane: `contains` is false for the box and for each box inside it.
    Outside,
    /// Neither is certain (a plane cuts the box, or a value is within the margin of 0 or not a number): test the boxes inside one by one.
    Straddle,
}

/// The margin of [`Frustum::classify`]: the plane sums are of at most a few thousand with `f64` rounding of about 1e-12.
const CLASS_EPS: f64 = 1e-6;

/// `Frustum.getInstance()`'s planes.
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    planes: [[f32; 4]; 6],
    /// The model-view matrix the planes were made with (the camera's; `occlusion` takes the eye from it).
    model: [f32; 16],
    /// The projection matrix they were made with (SOD-6 takes the near plane's reach from it).
    projection: [f32; 16],
    /// GP-4 T-3: the planes in the layout of [`Frustum::contains`]' fast path.
    fast: Fast,
}

/// GP-4 T-3 (C11): the planes of a frustum with each plane's per-axis corner choice (see [`Frustum::contains`]).
///
/// `contains` asks whether any of a box's eight corners is in front of each plane, i.e. whether `((a*x + b*y) + c*z) + d > 0` for some corner. IEEE
/// multiplication and addition are monotone in each operand, so that sum, with the operations in that order and no fused multiply-add, is largest at the
/// one corner that takes each axis' larger coordinate where the plane's coefficient is `>= 0` and the smaller where it is negative: when no other corner
/// is in front, that one is not either. One sum per plane then gives exactly the answer of the eight, and two planes go through one SSE2 register.
/// Boxes and planes that break the argument (a non-finite number, an inverted box) take the scalar loop.
#[derive(Clone, Copy, Debug)]
struct Fast {
    /// Every plane number is finite.
    finite: bool,
    /// Per plane: whether its coefficient on the axis is `>= 0` (take the larger coordinate).
    take_max: [[bool; 3]; 6],
    a: [f64; 6],
    b: [f64; 6],
    c: [f64; 6],
    d: [f64; 6],
}

impl Fast {
    fn new(planes: &[[f32; 4]; 6]) -> Fast {
        let mut f = Fast { finite: true, take_max: [[false; 3]; 6], a: [0.0; 6], b: [0.0; 6], c: [0.0; 6], d: [0.0; 6] };
        for (i, pl) in planes.iter().enumerate() {
            f.finite &= pl.iter().all(|v| v.is_finite());
            f.take_max[i] = [pl[0] >= 0.0, pl[1] >= 0.0, pl[2] >= 0.0];
            (f.a[i], f.b[i], f.c[i], f.d[i]) = (f64::from(pl[0]), f64::from(pl[1]), f64::from(pl[2]), f64::from(pl[3]));
        }
        f
    }
}

impl Frustum {
    /// `Frustum.compute`: `clip = model * projection` (row by row, as the original writes it), then the planes
    /// right, left, bottom, top, far, near, each normalised by `MathHelper.sqrt(a*a + b*b + c*c)`.
    pub fn from_matrices(projection: &[f32; 16], model: &[f32; 16]) -> Self {
        let (p, m) = (projection, model);
        let mut c = [0f32; 16];
        for r in 0..4 {
            for col in 0..4 {
                c[r * 4 + col] = m[r * 4] * p[col] + m[r * 4 + 1] * p[4 + col] + m[r * 4 + 2] * p[8 + col] + m[r * 4 + 3] * p[12 + col];
            }
        }
        let mut planes = [[0f32; 4]; 6];
        // (the sign of the clip column and which one: `c3 -/+ c0`, `c3 +/- c1`, `c3 -/+ c2`)
        let defs: [(usize, f32); 6] = [(0, -1.0), (0, 1.0), (1, 1.0), (1, -1.0), (2, -1.0), (2, 1.0)];
        for (i, &(k, sign)) in defs.iter().enumerate() {
            let mut v = [0f32; 4];
            for (row, slot) in v.iter_mut().enumerate() {
                let (a, b) = (c[row * 4 + 3], c[row * 4 + k]);
                *slot = if sign > 0.0 { a + b } else { a - b };
            }
            let len = ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt() as f32;
            for x in v.iter_mut() {
                *x /= len;
            }
            planes[i] = v;
        }
        Self { planes, model: *model, projection: *projection, fast: Fast::new(&planes) }
    }

    /// The model-view matrix the planes were made with.
    pub fn model(&self) -> &[f32; 16] {
        &self.model
    }

    /// The projection matrix the planes were made with.
    pub fn projection(&self) -> &[f32; 16] {
        &self.projection
    }

    /// `FrustumData.contains`: false when all eight corners are behind one plane. Boxes are relative to the camera.
    ///
    /// GP-4 T-3: one sum per plane (the one corner that can be in front, see [`Fast`]), two planes to an SSE2 register on x86-64; the answer is exactly
    /// [`Frustum::contains_scalar`]'s, which a test compares on random frusta and boxes.
    pub fn contains(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        // (coordinates of at most 1e15: the sums cannot overflow, so none is a NaN and the monotone argument of `Fast` holds)
        let finite = min.iter().chain(max.iter()).all(|v| v.abs() < 1e15);
        if !(self.fast.finite && finite && min[0] <= max[0] && min[1] <= max[1] && min[2] <= max[2]) {
            return self.contains_scalar(min, max);
        }
        #[cfg(target_arch = "x86_64")]
        {
            self.contains_sse2(min, max)
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.contains_corner(min, max)
        }
    }

    /// The best corner of each plane, one plane after the other (the portable form of the fast path).
    #[cfg(any(test, not(target_arch = "x86_64")))]
    fn contains_corner(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        let f = &self.fast;
        for i in 0..6 {
            let t = f.take_max[i];
            let x = if t[0] { max[0] } else { min[0] };
            let y = if t[1] { max[1] } else { min[1] };
            let z = if t[2] { max[2] } else { min[2] };
            if f.a[i] * x + f.b[i] * y + f.c[i] * z + f.d[i] > 0.0 {
                continue;
            }
            return false;
        }
        true
    }

    #[cfg(target_arch = "x86_64")]
    fn contains_sse2(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        use std::arch::x86_64::{_mm_add_pd, _mm_and_pd, _mm_andnot_pd, _mm_castsi128_pd, _mm_cmpgt_pd, _mm_loadu_pd, _mm_movemask_pd, _mm_mul_pd, _mm_or_pd, _mm_set1_epi32, _mm_set1_pd, _mm_setzero_pd};
        let f = &self.fast;
        let ones = |b: bool| f64::from_bits(if b { u64::MAX } else { 0 });
        // SAFETY: SSE2 is part of the x86-64 baseline; every load reads two `f64` of an array of six or of a local array of two.
        unsafe {
            let lo = [_mm_set1_pd(min[0]), _mm_set1_pd(min[1]), _mm_set1_pd(min[2])];
            let hi = [_mm_set1_pd(max[0]), _mm_set1_pd(max[1]), _mm_set1_pd(max[2])];
            let zero = _mm_setzero_pd();
            let mut all = _mm_castsi128_pd(_mm_set1_epi32(-1));
            for i in (0..6).step_by(2) {
                let mut s = [zero; 3];
                for axis in 0..3 {
                    // (all ones in a lane whose plane takes the larger coordinate)
                    let mask = _mm_loadu_pd([ones(f.take_max[i][axis]), ones(f.take_max[i + 1][axis])].as_ptr());
                    s[axis] = _mm_or_pd(_mm_and_pd(mask, hi[axis]), _mm_andnot_pd(mask, lo[axis]));
                }
                let (a, b, c, d) = (_mm_loadu_pd(f.a.as_ptr().add(i)), _mm_loadu_pd(f.b.as_ptr().add(i)), _mm_loadu_pd(f.c.as_ptr().add(i)), _mm_loadu_pd(f.d.as_ptr().add(i)));
                let sum = _mm_add_pd(_mm_add_pd(_mm_add_pd(_mm_mul_pd(a, s[0]), _mm_mul_pd(b, s[1])), _mm_mul_pd(c, s[2])), d);
                all = _mm_and_pd(all, _mm_cmpgt_pd(sum, zero));
            }
            _mm_movemask_pd(all) == 3
        }
    }

    /// The original's loop: all eight corners of the box against each plane, the first corner in front passes the plane. The reference of the fast path.
    pub fn contains_scalar(&self, min: [f64; 3], max: [f64; 3]) -> bool {
        for pl in &self.planes {
            let (a, b, c, d) = (pl[0] as f64, pl[1] as f64, pl[2] as f64, pl[3] as f64);
            let mut any = false;
            for corner in 0..8 {
                let x = if corner & 1 == 0 { min[0] } else { max[0] };
                let y = if corner & 2 == 0 { min[1] } else { max[1] };
                let z = if corner & 4 == 0 { min[2] } else { max[2] };
                if a * x + b * y + c * z + d > 0.0 {
                    any = true;
                    break;
                }
            }
            if !any {
                return false;
            }
        }
        true
    }

    /// SOD-19: [`Class`] of the box (relative to the camera) against the planes. Per plane the smallest and the largest corner sum
    /// are found from the signs of its normal instead of eight sums.
    pub fn classify(&self, min: [f64; 3], max: [f64; 3]) -> Class {
        let mut inside = true;
        for pl in &self.planes {
            let (a, b, c, d) = (pl[0] as f64, pl[1] as f64, pl[2] as f64, pl[3] as f64);
            let (ax, bx, cx) = (if a >= 0.0 { (min[0], max[0]) } else { (max[0], min[0]) }, if b >= 0.0 { (min[1], max[1]) } else { (max[1], min[1]) }, if c >= 0.0 { (min[2], max[2]) } else { (max[2], min[2]) });
            let lo = a * ax.0 + b * bx.0 + c * cx.0 + d;
            let hi = a * ax.1 + b * bx.1 + c * cx.1 + d;
            if hi < -CLASS_EPS {
                return Class::Outside;
            }
            // (a number that is not one fails both comparisons: Straddle)
            if lo.partial_cmp(&CLASS_EPS) != Some(std::cmp::Ordering::Greater) {
                inside = false;
            }
        }
        if inside {
            Class::Inside
        } else {
            Class::Straddle
        }
    }

    /// [`Frustum::classify`] with the camera at `offset`, like [`Frustum::is_visible`].
    pub fn classify_at(&self, offset: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> Class {
        self.classify([min[0] - offset.0, min[1] - offset.1, min[2] - offset.2], [max[0] - offset.0, max[1] - offset.1, max[2] - offset.2])
    }

    /// `FrustumCuller.isVisible(box)` with the camera at `offset`.
    pub fn is_visible(&self, offset: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> bool {
        self.contains([min[0] - offset.0, min[1] - offset.1, min[2] - offset.2], [max[0] - offset.0, max[1] - offset.1, max[2] - offset.2])
    }

    /// Reads the current GL matrices (`glGetFloat(GL_PROJECTION_MATRIX / GL_MODELVIEW_MATRIX)`); waits for every queued command.
    pub fn from_gl() -> Self {
        let (p, m) = crate::cam_matrix::read_gl();
        Self::from_matrices(&p, &m)
    }

    /// `Frustum.getInstance()` of the world camera: the matrices the camera's set-up made, kept on the CPU (`cam_matrix`; no read-back);
    /// the pipeline's when no world camera has been set up.
    pub fn current() -> Self {
        let (p, m) = crate::cam_matrix::matrices();
        Self::from_matrices(&p, &m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A column-major `gluPerspective(90, 1, 0.05, 100)` and the identity model-view (the camera looks down -z).
    fn looking_down_z() -> Frustum {
        let (n, f) = (0.05f32, 100.0f32);
        let mut p = [0f32; 16];
        p[0] = 1.0;
        p[5] = 1.0;
        p[10] = (f + n) / (n - f);
        p[11] = -1.0;
        p[14] = 2.0 * f * n / (n - f);
        let mut m = [0f32; 16];
        for i in 0..4 {
            m[i * 5] = 1.0;
        }
        Frustum::from_matrices(&p, &m)
    }

    #[test]
    fn boxes_in_front_are_visible_and_behind_are_not() {
        let f = looking_down_z();
        assert!(f.contains([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
        assert!(!f.contains([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
        // beyond the far plane, and far off to the side
        assert!(!f.contains([-1.0, -1.0, -210.0], [1.0, 1.0, -200.0]));
        assert!(!f.contains([60.0, -1.0, -11.0], [62.0, 1.0, -9.0]));
        // a box that only touches the view from the side still counts
        assert!(f.contains([8.0, -1.0, -11.0], [12.0, 1.0, -9.0]));
    }

    #[test]
    fn the_camera_offset_moves_the_box() {
        let f = looking_down_z();
        assert!(f.is_visible((100.0, 64.0, 100.0), [99.0, 63.0, 89.0], [101.0, 65.0, 91.0]));
        assert!(!f.is_visible((100.0, 64.0, 100.0), [99.0, 63.0, 109.0], [101.0, 65.0, 111.0]));
    }

    /// D206: the 0.2 x 0.2 box of a sleeping player lies 0.12 to 0.32 under the pillow camera (the entity's position is its eyes,
    /// 0.2 above the box's floor, and the camera sits 0.12 above that): even a 90 degree view does not reach it, so
    /// `renderEntities` never draws the body the camera looks from.
    #[test]
    fn the_box_under_the_pillow_camera_is_culled() {
        let f = looking_down_z();
        assert!(!f.contains([-0.1, -0.32, -0.1], [0.1, -0.12, 0.1]));
        // (a box as low but a metre ahead is in view)
        assert!(f.contains([-0.1, -0.32, -1.1], [0.1, -0.12, -0.9]));
    }

    /// A small deterministic generator (xorshift64*), so the random cases are the same on every machine.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.unit()
        }
    }

    /// A random camera: a perspective projection and a model-view with a random rotation and a translation, in the layout the game reads back.
    fn random_frustum(r: &mut Rng) -> Frustum {
        let (fov, aspect, n, f) = (r.range(0.3, 2.2), r.range(0.6, 2.4), r.range(0.02, 0.3), r.range(60.0, 700.0));
        let t = 1.0 / (fov / 2.0).tan();
        let mut p = [0f32; 16];
        p[0] = (t / aspect) as f32;
        p[5] = t as f32;
        p[10] = ((f + n) / (n - f)) as f32;
        p[11] = -1.0;
        p[14] = (2.0 * f * n / (n - f)) as f32;
        let (yaw, pitch, roll) = (r.range(0.0, std::f64::consts::TAU), r.range(-1.5, 1.5), r.range(-0.3, 0.3));
        let (cy, sy, cp, sp, cr, sr) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin(), roll.cos(), roll.sin());
        // R = Rz(roll) * Rx(pitch) * Ry(yaw), column-major
        let ry = [[cy, 0.0, -sy], [0.0, 1.0, 0.0], [sy, 0.0, cy]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, sp], [0.0, -sp, cp]];
        let rz = [[cr, sr, 0.0], [-sr, cr, 0.0], [0.0, 0.0, 1.0]];
        let mul = |a: [[f64; 3]; 3], b: [[f64; 3]; 3]| {
            let mut o = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    o[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
                }
            }
            o
        };
        let rot = mul(rz, mul(rx, ry));
        let mut m = [0f32; 16];
        for i in 0..3 {
            for j in 0..3 {
                m[j * 4 + i] = rot[i][j] as f32;
            }
        }
        m[12] = r.range(-5.0, 5.0) as f32;
        m[13] = r.range(-5.0, 5.0) as f32;
        m[14] = r.range(-5.0, 5.0) as f32;
        m[15] = 1.0;
        Frustum::from_matrices(&p, &m)
    }

    /// GP-4 T-3: the fast `contains` (and its portable form) gives the answer of the original's eight-corner loop for every box: random cameras,
    /// section-sized and entity-sized boxes anywhere round the camera, boxes whose corners lie on a plane, degenerate boxes.
    #[test]
    fn the_fast_contains_equals_the_scalar_loop() {
        let mut r = Rng(0x9E37_79B9_7F4A_7C15);
        let (mut inside, mut outside) = (0u32, 0u32);
        for _ in 0..400 {
            let f = random_frustum(&mut r);
            for _ in 0..500 {
                let size = if r.unit() < 0.5 { [16.0, 16.0, 16.0] } else { [r.range(0.0, 3.0), r.range(0.0, 3.0), r.range(0.0, 3.0)] };
                let reach = if r.unit() < 0.5 { 40.0 } else { 300.0 };
                // (some coordinates on a coarse grid: more boxes with exact sums and boxes with a face on a plane)
                let at = |r: &mut Rng| if r.unit() < 0.2 { (r.range(-reach, reach) / 16.0).round() * 16.0 } else { r.range(-reach, reach) };
                let lo = [at(&mut r), at(&mut r), at(&mut r)];
                let hi = [lo[0] + size[0], lo[1] + size[1], lo[2] + size[2]];
                let want = f.contains_scalar(lo, hi);
                assert_eq!(f.contains(lo, hi), want, "box {lo:?} {hi:?}");
                assert_eq!(f.contains_corner(lo, hi), want, "portable form, box {lo:?} {hi:?}");
                if want {
                    inside += 1;
                } else {
                    outside += 1;
                }
            }
        }
        // (the cases cover both answers)
        assert!(inside > 10_000 && outside > 10_000, "{inside} in, {outside} out");
    }

    /// The boxes and planes the fast path hands to the scalar loop give its answer: an inverted box, a box with a NaN or an infinite corner, a plane that
    /// is not a number.
    #[test]
    fn contains_takes_the_scalar_loop_for_odd_numbers() {
        let mut r = Rng(7);
        let f = random_frustum(&mut r);
        let boxes = [
            ([5.0, 5.0, 5.0], [-5.0, -5.0, -5.0]),
            ([f64::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]),
            ([-1.0, -1.0, -1.0], [f64::INFINITY, 1.0, 1.0]),
            ([f64::NEG_INFINITY, -1.0, -20.0], [f64::INFINITY, 1.0, -10.0]),
            ([-1e20, -1e20, -1e20], [1e20, 1e20, 1e20]),
            ([0.0; 3], [0.0; 3]),
        ];
        for (lo, hi) in boxes {
            assert_eq!(f.contains(lo, hi), f.contains_scalar(lo, hi), "{lo:?} {hi:?}");
        }
        let nan = Frustum::from_matrices(&[f32::NAN; 16], &[1.0; 16]);
        for (lo, hi) in boxes {
            assert_eq!(nan.contains(lo, hi), nan.contains_scalar(lo, hi));
        }
    }

    /// GP-4 T-3's timing (`cargo test --release -- --ignored frustum_contains_timing --nocapture`): ns per box, the scalar loop against the fast path, on
    /// section-sized boxes round a random camera (the mix `cullChunks` and the entity culling ask).
    #[test]
    #[ignore = "timing only"]
    fn frustum_contains_timing() {
        let mut r = Rng(99);
        let f = random_frustum(&mut r);
        let boxes: Vec<Case> = (0..4096)
            .map(|_| {
                let lo = [r.range(-300.0, 300.0), r.range(-60.0, 200.0), r.range(-300.0, 300.0)];
                (lo, [lo[0] + 16.0, lo[1] + 16.0, lo[2] + 16.0])
            })
            .collect();
        type Case = ([f64; 3], [f64; 3]);
        let run = |name: &str, g: &dyn Fn(&Case) -> bool| {
            let t = std::time::Instant::now();
            let mut n = 0usize;
            for _ in 0..500 {
                n += boxes.iter().filter(|b| g(std::hint::black_box(b))).count();
            }
            let ns = t.elapsed().as_nanos() as f64 / (500.0 * boxes.len() as f64);
            println!("{name}: {ns:.2} ns per box ({n} in)");
        };
        run("scalar", &|b| f.contains_scalar(b.0, b.1));
        run("fast", &|b| f.contains(b.0, b.1));
        run("corner", &|b| f.contains_corner(b.0, b.1));
    }
}
