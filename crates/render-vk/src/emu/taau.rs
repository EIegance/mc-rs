//! TAAU (AA-2; **not vanilla**, Rust-only, off by default): the maths of the temporal upscaler, kept free of Vulkan so it can be tested.
//!
//! The world is drawn into the render-scale target (50 to 100 % of the window) with the projection moved by a sub-pixel *jitter* that cycles
//! through a Halton(2, 3) sequence; when the world ends, the resolve pass (`shaders/taau_resolve.wgsl`) reconstructs the output pixels from
//! the last frames: it gathers the jittered samples around each output pixel, reprojects the history with the camera's motion, clamps it to
//! the colours of the neighbourhood and blends. The sharpen pass (`shaders/taau_sharpen.wgsl`) writes the frame.
//!
//! Motion vectors: the camera's only (the depth of the world target and the previous frame's view-projection); the emulator draws the
//! entities from GL matrices, so no per-object previous matrices exist. A moving mob is caught by the history clamp and by the faster blend
//! where the clamp had to move the history far (see the shader).
//!
//! All matrices are column-major (`m[column * 4 + row]`), as OpenGL's.

/// A 4x4 matrix, column-major.
pub type Mat = [f64; 16];

/// The identity.
pub const IDENTITY: Mat = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// The most phases of the jitter sequence.
pub const MAX_PHASES: u32 = 32;

/// A camera cut: the camera moved farther than this many blocks in one frame (a teleport).
pub const CUT_DISTANCE: f64 = 8.0;

/// A camera cut: the projection's focal length (`m[0]`, `m[5]`) changed by more than this factor in one frame (a jump of the field of view).
pub const CUT_FOCAL_RATIO: f64 = 1.5;

/// The `index`-th element (from 1) of the Halton sequence of `base`, in `[0, 1)`.
pub fn halton(mut index: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0f64, 0.0f64);
    while index > 0 {
        f /= f64::from(base);
        r += f * f64::from(index % base);
        index /= base;
    }
    r as f32
}

/// How many phases the jitter cycles through at a render scale: eight at 100 %, and `8 / scale^2` below (every pixel of the output must be hit
/// by a sample), at most [`MAX_PHASES`].
pub fn phase_count(percent: u32) -> u32 {
    let p = f64::from(percent.clamp(25, 100)) / 100.0;
    ((8.0 / (p * p)).round() as u32).clamp(8, MAX_PHASES)
}

/// The jitter of frame `frame`, in pixels of the world target, each in `[-0.5, 0.5)`: the image is moved right and down by this much.
pub fn jitter(frame: u64, percent: u32) -> [f32; 2] {
    let phases = u64::from(phase_count(percent));
    let i = (frame % phases) as u32 + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}

/// The jitter in GL clip space for a world target of `size` pixels: x to the right, y up (so a downward shift of the image is negative).
pub fn jitter_ndc(jitter: [f32; 2], size: (u32, u32)) -> [f32; 2] {
    [2.0 * jitter[0] / size.0.max(1) as f32, -2.0 * jitter[1] / size.1.max(1) as f32]
}

/// `T(ndc) * P`: the projection moved by `ndc` in clip space (what `glTranslatef` before `gluPerspective` gives), for the passes that read the
/// projection as a value.
pub fn jitter_projection(p: &[f32; 16], ndc: [f32; 2]) -> [f32; 16] {
    let mut m = *p;
    for c in 0..4 {
        let w = p[c * 4 + 3];
        m[c * 4] += ndc[0] * w;
        m[c * 4 + 1] += ndc[1] * w;
    }
    m
}

/// `a * b`.
pub fn mat_mul(a: &Mat, b: &Mat) -> Mat {
    let mut r = [0.0; 16];
    for c in 0..4 {
        for row in 0..4 {
            r[c * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[c * 4 + k]).sum();
        }
    }
    r
}

/// The inverse of `m` (Gauss-Jordan with partial pivoting); None for a singular matrix.
pub fn mat_inverse(m: &Mat) -> Option<Mat> {
    // rows of [m | I]
    let mut a = [[0.0f64; 8]; 4];
    for (r, row) in a.iter_mut().enumerate() {
        for c in 0..4 {
            row[c] = m[c * 4 + r];
        }
        row[4 + r] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[pivot][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, pivot);
        let d = a[col][col];
        for v in &mut a[col] {
            *v /= d;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    let pivot_row = a[col];
                    for (v, p) in a[r].iter_mut().zip(pivot_row) {
                        *v -= f * p;
                    }
                }
            }
        }
    }
    let mut out = [0.0; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = a[r][4 + c];
        }
    }
    Some(out)
}

/// A translation.
pub fn translation(t: [f64; 3]) -> Mat {
    let mut m = IDENTITY;
    m[12] = t[0];
    m[13] = t[1];
    m[14] = t[2];
    m
}

/// `m * v`.
pub fn transform(m: &Mat, v: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|r| (0..4).map(|c| m[c * 4 + r] * v[c]).sum())
}

fn widen(m: &[f32; 16]) -> Mat {
    m.map(f64::from)
}

/// The world camera of a frame, as the game sets it up: the projection *without* the jitter, the model-view (rotation, bobbing, the third
/// person's backwards step; the camera's position is not in it, the game draws everything relative to the camera) and the camera's position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFrame {
    pub proj: [f32; 16],
    pub mv: [f32; 16],
    pub pos: [f64; 3],
}

impl CameraFrame {
    /// The focal lengths of the projection (the x and y scale).
    fn focal(&self) -> (f64, f64) {
        (f64::from(self.proj[0]), f64::from(self.proj[5]))
    }
}

/// The matrix taking clip coordinates (GL, no jitter, depth in `[-1, 1]`) of the current frame to those of the previous frame, for a point that
/// did not move: `P' * MV' * T(pos - pos') * MV^-1 * P^-1`. None when a matrix of the current frame cannot be inverted.
pub fn reproject(cur: &CameraFrame, prev: &CameraFrame) -> Option<[f32; 16]> {
    let p_inv = mat_inverse(&widen(&cur.proj))?;
    let mv_inv = mat_inverse(&widen(&cur.mv))?;
    let d = [cur.pos[0] - prev.pos[0], cur.pos[1] - prev.pos[1], cur.pos[2] - prev.pos[2]];
    let m = mat_mul(&widen(&prev.proj), &mat_mul(&widen(&prev.mv), &mat_mul(&translation(d), &mat_mul(&mv_inv, &p_inv))));
    Some(m.map(|v| v as f32))
}

/// Whether the camera of `cur` is not a continuation of `prev`: it moved farther than [`CUT_DISTANCE`] blocks, or the field of view jumped.
pub fn is_cut(cur: &CameraFrame, prev: &CameraFrame) -> bool {
    let d = (0..3).map(|i| (cur.pos[i] - prev.pos[i]).powi(2)).sum::<f64>().sqrt();
    if !d.is_finite() || d > CUT_DISTANCE {
        return true;
    }
    let ((cx, cy), (px, py)) = (cur.focal(), prev.focal());
    let jumped = |a: f64, b: f64| !(a.is_finite() && b.is_finite()) || a == 0.0 || b == 0.0 || (a / b).abs() > CUT_FOCAL_RATIO || (b / a).abs() > CUT_FOCAL_RATIO;
    jumped(cx, px) || jumped(cy, py)
}

/// Why the history of a frame is not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// The first TAAU frame (the option was just switched on).
    First,
    /// The output size changed (the window was resized).
    Resized,
    /// The frame before was not a TAAU frame (a menu without the world, the option was off for a while, a failed pass).
    Gap,
    /// The camera cut ([`is_cut`]).
    Cut,
    /// The game said so (another dimension, another world, the F5 view).
    Requested,
}

/// What the resolve pass keeps between frames besides the images: the previous frame's camera, its serial number and the output size.
#[derive(Clone, Debug, Default)]
pub struct History {
    prev: Option<CameraFrame>,
    serial: u64,
    out: (u32, u32),
}

impl History {
    /// The previous frame's camera, when the history is usable for the frame `advance` was just called for (None after a reset).
    pub fn previous(&self) -> Option<CameraFrame> {
        self.prev
    }

    /// Moves to the frame `serial` with `cam`, output `out` pixels big. Returns the camera of the frame before when its history can be used, else
    /// the reason it cannot. `requested`: the game saw a reason of its own (a new world).
    pub fn advance(&mut self, cam: &CameraFrame, serial: u64, out: (u32, u32), requested: bool) -> Result<CameraFrame, Reset> {
        let before = self.prev.replace(*cam);
        let (last_serial, last_out) = (self.serial, self.out);
        self.serial = serial;
        self.out = out;
        let Some(prev) = before else { return Err(Reset::First) };
        if last_out != out {
            return Err(Reset::Resized);
        }
        if last_serial.checked_add(1) != Some(serial) {
            return Err(Reset::Gap);
        }
        if requested {
            return Err(Reset::Requested);
        }
        if is_cut(cam, &prev) {
            return Err(Reset::Cut);
        }
        Ok(prev)
    }

    /// Forgets everything (the history images were lost).
    pub fn clear(&mut self) {
        *self = History::default();
    }
}

/// What the client says about a TAAU frame (`Emu::taau_camera`), once the world camera is set up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaauFrame {
    pub camera: CameraFrame,
    /// The jitter that was put in the projection, in world-target pixels (see [`jitter`]).
    pub jitter: [f32; 2],
    /// Sharpening strength, 0 (none) to 1.
    pub sharpness: f32,
    /// The game saw a camera cut of its own.
    pub cut: bool,
}

/// RCAS' `con` for a strength in `[0, 1]`: 2^-stops with the stops running from 2 (weakest) to 0 (full); 0 turns the pass off.
pub fn sharpen_con(strength: f32) -> f32 {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.0 {
        0.0
    } else {
        (-2.0 * (1.0 - s)).exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perspective(fov_deg: f64, aspect: f64, near: f64, far: f64) -> [f32; 16] {
        let f = 1.0 / (fov_deg.to_radians() / 2.0).tan();
        let mut m = [0.0f64; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (far + near) / (near - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * near / (near - far);
        m.map(|v| v as f32)
    }

    fn rot_y(deg: f64) -> [f32; 16] {
        let (s, c) = deg.to_radians().sin_cos();
        let mut m = IDENTITY;
        m[0] = c;
        m[2] = -s;
        m[8] = s;
        m[10] = c;
        m.map(|v| v as f32)
    }

    fn cam(pos: [f64; 3], mv: [f32; 16]) -> CameraFrame {
        CameraFrame { proj: perspective(70.0, 16.0 / 9.0, 0.05, 256.0), mv, pos }
    }

    fn ndc_of(c: &CameraFrame, world: [f64; 3]) -> [f64; 3] {
        let rel = [world[0] - c.pos[0], world[1] - c.pos[1], world[2] - c.pos[2], 1.0];
        let clip = transform(&mat_mul(&widen(&c.proj), &widen(&c.mv)), rel);
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }

    fn close(a: [f64; 3], b: [f64; 3]) {
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 2e-4, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn halton_is_the_radical_inverse() {
        let base2: Vec<f32> = (1..=8).map(|i| halton(i, 2)).collect();
        assert_eq!(base2, [0.5, 0.25, 0.75, 0.125, 0.625, 0.375, 0.875, 0.0625]);
        let base3: Vec<f32> = (1..=4).map(|i| halton(i, 3)).collect();
        for (got, want) in base3.iter().zip([1.0 / 3.0, 2.0 / 3.0, 1.0 / 9.0, 4.0 / 9.0]) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
    }

    #[test]
    fn the_jitter_stays_inside_a_pixel_and_cycles() {
        for percent in [50, 75, 100] {
            let n = u64::from(phase_count(percent));
            let mut seen = std::collections::HashSet::new();
            for f in 0..n {
                let j = jitter(f, percent);
                assert!(j.iter().all(|v| (-0.5..0.5).contains(v)), "{j:?}");
                assert_eq!(j, jitter(f + n, percent), "the sequence repeats after {n} frames");
                assert_eq!(j, jitter(f + 7 * n, percent));
                assert!(seen.insert(j.map(f32::to_bits)), "no phase repeats inside the cycle");
            }
        }
        assert_eq!(jitter(0, 100), [0.0, halton(1, 3) - 0.5]);
        assert_eq!(jitter(0, 100)[0], 0.0);
        // the mean of a cycle is near the pixel centre
        let n = phase_count(50);
        let sum: [f32; 2] = (0..u64::from(n)).fold([0.0; 2], |a, f| {
            let j = jitter(f, 50);
            [a[0] + j[0], a[1] + j[1]]
        });
        assert!(sum[0].abs() / (n as f32) < 0.06 && sum[1].abs() / (n as f32) < 0.06, "{sum:?}");
    }

    #[test]
    fn the_phase_count_grows_as_the_picture_shrinks() {
        assert_eq!(phase_count(100), 8);
        assert_eq!(phase_count(75), 14);
        assert_eq!(phase_count(50), 32);
        assert_eq!(phase_count(25), MAX_PHASES);
        assert_eq!(phase_count(1), MAX_PHASES);
        assert_eq!(phase_count(400), 8);
    }

    #[test]
    fn the_jitter_in_clip_space_moves_the_image_by_the_jitter() {
        let size = (960, 540);
        let j = [0.25f32, -0.4];
        let ndc = jitter_ndc(j, size);
        let p = perspective(70.0, 16.0 / 9.0, 0.05, 256.0);
        let jp = jitter_projection(&p, ndc);
        // a point straight ahead: unjittered at the centre of the screen
        let clip = |m: &[f32; 16], v: [f64; 4]| transform(&widen(m), v);
        let v = [0.0, 0.0, -10.0, 1.0];
        let (a, b) = (clip(&p, v), clip(&jp, v));
        let (ax, ay) = (a[0] / a[3], a[1] / a[3]);
        let (bx, by) = (b[0] / b[3], b[1] / b[3]);
        // in pixels (x right, y down): ndc 2 = the whole width / height
        let (dx, dy) = ((bx - ax) * 0.5 * f64::from(size.0), -(by - ay) * 0.5 * f64::from(size.1));
        assert!((dx - f64::from(j[0])).abs() < 1e-4 && (dy - f64::from(j[1])).abs() < 1e-4, "{dx} {dy}");
        // depth and w are untouched
        assert_eq!((a[2], a[3]), (b[2], b[3]));
        // the same as the product with a translation matrix
        let t = {
            let mut t = IDENTITY;
            t[12] = f64::from(ndc[0]);
            t[13] = f64::from(ndc[1]);
            t
        };
        let prod = mat_mul(&t, &widen(&p));
        for i in 0..16 {
            assert!((prod[i] - f64::from(jp[i])).abs() < 1e-5, "{i}");
        }
    }

    #[test]
    fn the_inverse_multiplies_to_the_identity() {
        let m = mat_mul(&widen(&perspective(80.0, 1.5, 0.05, 512.0)), &widen(&rot_y(33.0)));
        let inv = mat_inverse(&m).unwrap();
        let id = mat_mul(&m, &inv);
        for i in 0..16 {
            assert!((id[i] - IDENTITY[i]).abs() < 1e-9, "{i}: {}", id[i]);
        }
        assert!(mat_inverse(&[0.0; 16]).is_none());
    }

    #[test]
    fn a_still_camera_reprojects_every_point_onto_itself() {
        let c = cam([10.0, 70.0, -4.0], rot_y(25.0));
        let m = reproject(&c, &c).unwrap();
        for ndc in [[0.0, 0.0, 0.9], [-0.7, 0.4, 0.2], [0.9, -0.9, -0.5]] {
            let r = transform(&widen(&m), [ndc[0], ndc[1], ndc[2], 1.0]);
            close([r[0] / r[3], r[1] / r[3], r[2] / r[3]], ndc);
        }
    }

    #[test]
    fn a_moving_camera_reprojects_a_static_point_to_where_it_was() {
        let prev = cam([0.0, 64.0, 0.0], rot_y(0.0));
        let cur = cam([1.0, 64.0, 0.5], rot_y(4.0));
        let m = reproject(&cur, &prev).unwrap();
        for world in [[2.0, 64.0, -10.0], [-3.0, 66.0, -20.0], [0.5, 60.0, -6.0]] {
            let now = ndc_of(&cur, world);
            let before = ndc_of(&prev, world);
            let r = transform(&widen(&m), [now[0], now[1], now[2], 1.0]);
            close([r[0] / r[3], r[1] / r[3], r[2] / r[3]], before);
        }
    }

    #[test]
    fn a_pure_turn_moves_the_sky_but_not_by_the_camera_step() {
        // a point at the far plane: only the rotation matters, a translation of a few blocks changes it by under a pixel
        let prev = cam([0.0, 64.0, 0.0], rot_y(0.0));
        let cur = cam([2.0, 64.0, 0.0], rot_y(1.0));
        let m = reproject(&cur, &prev).unwrap();
        let far = [-2.0, 64.0, -255.0];
        let now = ndc_of(&cur, far);
        let r = transform(&widen(&m), [now[0], now[1], now[2], 1.0]);
        close([r[0] / r[3], r[1] / r[3], r[2] / r[3]], ndc_of(&prev, far));
    }

    #[test]
    fn a_long_step_or_a_jump_of_the_field_of_view_is_a_cut() {
        let a = cam([0.0, 64.0, 0.0], rot_y(0.0));
        assert!(!is_cut(&a, &a));
        assert!(!is_cut(&cam([0.4, 64.0, 0.4], rot_y(0.0)), &a), "walking");
        assert!(!is_cut(&cam([0.0, 64.0, 0.0], rot_y(170.0)), &a), "a fast turn is not a cut");
        assert!(!is_cut(&cam([3.9, 64.0, 0.0], rot_y(0.0)), &a), "falling fast");
        assert!(is_cut(&cam([20.0, 64.0, 0.0], rot_y(0.0)), &a), "a teleport");
        assert!(is_cut(&cam([0.0, 64.0, 8.5], rot_y(0.0)), &a));
        let mut zoomed = a;
        zoomed.proj = perspective(20.0, 16.0 / 9.0, 0.05, 256.0);
        assert!(is_cut(&zoomed, &a), "a jump from 70 to 20 degrees");
        let mut wide = a;
        wide.proj = perspective(90.0, 16.0 / 9.0, 0.05, 256.0);
        assert!(!is_cut(&wide, &a), "the sprint's fov step");
        let mut bad = a;
        bad.pos[0] = f64::NAN;
        assert!(is_cut(&bad, &a), "a broken camera");
    }

    #[test]
    fn the_history_is_reset_by_every_trigger_and_only_by_them() {
        let c0 = cam([0.0, 64.0, 0.0], rot_y(0.0));
        let c1 = cam([0.2, 64.0, 0.0], rot_y(1.0));
        let mut h = History::default();
        let out = (1920, 1080);
        assert_eq!(h.advance(&c0, 10, out, false), Err(Reset::First));
        assert_eq!(h.advance(&c1, 11, out, false), Ok(c0), "the next frame continues");
        assert_eq!(h.advance(&c1, 12, out, false), Ok(c1), "a still camera continues");
        // a resize
        assert_eq!(h.advance(&c1, 13, (1280, 720), false), Err(Reset::Resized));
        assert_eq!(h.advance(&c1, 14, (1280, 720), false), Ok(c1), "the frame after a reset continues again");
        // a frame that was not a TAAU frame (a menu, the option off)
        assert_eq!(h.advance(&c1, 16, (1280, 720), false), Err(Reset::Gap));
        assert_eq!(h.advance(&c1, 15, (1280, 720), false), Err(Reset::Gap), "a serial going back");
        // the game's own request: a dimension change
        assert_eq!(h.advance(&c1, 16, (1280, 720), true), Err(Reset::Requested));
        assert_eq!(h.advance(&c1, 17, (1280, 720), false), Ok(c1));
        // a teleport
        let far = cam([500.0, 64.0, 0.0], rot_y(1.0));
        assert_eq!(h.advance(&far, 18, (1280, 720), false), Err(Reset::Cut));
        assert_eq!(h.advance(&far, 19, (1280, 720), false), Ok(far));
        // cleared
        h.clear();
        assert_eq!(h.advance(&far, 20, (1280, 720), false), Err(Reset::First));
    }

    #[test]
    fn the_sharpen_strength_maps_to_rcas_stops() {
        assert_eq!(sharpen_con(0.0), 0.0);
        assert_eq!(sharpen_con(-1.0), 0.0);
        assert_eq!(sharpen_con(1.0), 1.0);
        assert_eq!(sharpen_con(2.0), 1.0);
        assert!((sharpen_con(0.5) - 0.5).abs() < 1e-6);
        assert!((sharpen_con(0.01) - 0.25).abs() < 0.01, "the weakest non-zero strength is two stops down");
    }
}
