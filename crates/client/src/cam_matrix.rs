//! The world pass's projection and model-view matrices, kept on the CPU as well (slice Q19).
//!
//! `Frustum.getInstance()` reads the pipeline's matrices back with `glGetFloat`; the read waits for every command queued before it (the
//! previous frame's drawing), 0.8 ms of a 2 ms frame, and the entity pass read them again after the terrain was queued. The camera's
//! matrices are built from a handful of calls (`gluPerspective`, the hurt tilt, the bobbing, the portal wobble, `transformCamera`), so the
//! calls are mirrored here: each wrapper makes the GL call and, while the world camera is being set up, applies the same product to a CPU
//! copy in `float`, as the GL specification and the drivers define `glRotatef` / `glTranslatef` / `glScalef` (`M = M * T`, column major).
//!
//! `MC_FRUSTUM_CHECK=1` compares the copy with `glGetFloat` at every use and prints the largest difference (and counts the frames that differ
//! at all); `MC_GL_FRUSTUM=1` reads the pipeline as before.

use render_gl::gl;
use std::cell::RefCell;

#[derive(Clone, Copy)]
struct State {
    proj: [f32; 16],
    mv: [f64; 16],
    recording: bool,
    valid: bool,
}

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
const IDENTITY64: [f64; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { proj: IDENTITY, mv: IDENTITY64, recording: false, valid: false }) };
}

/// `M * R` for column-major matrices (`glMultMatrixf` semantics).
fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut r = [0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            r[col * 4 + row] = a[row] * b[col * 4] + a[4 + row] * b[col * 4 + 1] + a[8 + row] * b[col * 4 + 2] + a[12 + row] * b[col * 4 + 3];
        }
    }
    r
}

/// The matrix `glRotatef(angle degrees, x, y, z)` multiplies with (the axis normalised).
fn rotation(angle: f32, x: f32, y: f32, z: f32) -> [f64; 16] {
    let (x, y, z) = (x as f64, y as f64, z as f64);
    let len = (x * x + y * y + z * z).sqrt();
    let (x, y, z) = if len == 0.0 || len == 1.0 { (x, y, z) } else { (x / len, y / len, z / len) };
    let rad = angle as f64 * std::f64::consts::PI / 180.0;
    let (s, c) = (rad.sin(), rad.cos());
    let t = 1.0 - c;
    [
        x * x * t + c,
        y * x * t + z * s,
        z * x * t - y * s,
        0.0,
        x * y * t - z * s,
        y * y * t + c,
        z * y * t + x * s,
        0.0,
        x * z * t + y * s,
        y * z * t - x * s,
        z * z * t + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

fn with_recording(f: impl FnOnce(&mut State)) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.recording {
            f(&mut s);
        }
    });
}

/// `LoadIdentity` + `gluPerspective` on the projection (made by the caller with [`render_gl::glu_perspective`], which returns the matrix it
/// multiplied the identity with) and `LoadIdentity` on the model-view: the world camera's set-up starts.
pub fn begin(projection: [f32; 16]) {
    STATE.with(|s| *s.borrow_mut() = State { proj: projection, mv: IDENTITY64, recording: true, valid: false });
}

/// The camera is set up: its matrices are the ones the frame's culling and entity pass read.
pub fn end() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.recording = false;
        s.valid = true;
    });
}

/// `glTranslatef`.
pub fn translatef(x: f32, y: f32, z: f32) {
    unsafe { gl::Translatef(x, y, z) };
    with_recording(|s| {
        let (x, y, z) = (x as f64, y as f64, z as f64);
        let m = &mut s.mv;
        for row in 0..4 {
            m[12 + row] += m[row] * x + m[4 + row] * y + m[8 + row] * z;
        }
    });
}

/// `glRotatef`.
pub fn rotatef(angle: f32, x: f32, y: f32, z: f32) {
    unsafe { gl::Rotatef(angle, x, y, z) };
    with_recording(|s| s.mv = mul(&s.mv, &rotation(angle, x, y, z)));
}

/// `glScalef`.
pub fn scalef(x: f32, y: f32, z: f32) {
    unsafe { gl::Scalef(x, y, z) };
    with_recording(|s| {
        for (col, k) in [x as f64, y as f64, z as f64].into_iter().enumerate() {
            for row in 0..4 {
                s.mv[col * 4 + row] *= k;
            }
        }
    });
}

/// The world camera's matrices (projection, model-view) as the CPU copy has them, once the camera is set up.
pub fn current() -> Option<([f32; 16], [f32; 16])> {
    STATE.with(|s| {
        let s = s.borrow();
        s.valid.then(|| (s.proj, s.mv.map(|v| v as f32)))
    })
}

/// What `Frustum.getInstance()` reads: the pipeline's matrices (`glGetFloat`).
pub fn read_gl() -> ([f32; 16], [f32; 16]) {
    let (mut p, mut m) = ([0f32; 16], [0f32; 16]);
    unsafe {
        gl::GetFloatv(gl::PROJECTION_MATRIX, p.as_mut_ptr());
        gl::GetFloatv(gl::MODELVIEW_MATRIX, m.as_mut_ptr());
    }
    (p, m)
}

fn mode() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        if std::env::var_os("MC_GL_FRUSTUM").is_some() {
            1
        } else if std::env::var_os("MC_FRUSTUM_CHECK").is_some() {
            2
        } else {
            0
        }
    })
}

/// The matrices `Frustum.getInstance()` sees: the CPU copy while the world camera's is current, else (or with `MC_GL_FRUSTUM`) the pipeline's.
pub fn matrices() -> ([f32; 16], [f32; 16]) {
    let cpu = if mode() == 1 { None } else { current() };
    match (cpu, mode()) {
        (Some(c), 2) => {
            let g = read_gl();
            let diff = |a: &[f32; 16], b: &[f32; 16]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
            let (dp, dm) = (diff(&c.0, &g.0), diff(&c.1, &g.1));
            thread_local! { static COUNT: std::cell::Cell<(u64, u64, f32)> = const { std::cell::Cell::new((0, 0, 0.0)) }; }
            COUNT.with(|n| {
                let (all, bad, worst) = n.get();
                let bad = bad + (c.0 != g.0 || c.1 != g.1) as u64;
                let worst = worst.max(dp).max(dm);
                n.set((all + 1, bad, worst));
                if (all + 1) % 500 == 0 || (dp.max(dm) > 1e-4 && bad < 20) {
                    eprintln!("[frustum-check] {} reads, {} differ in some bit, worst difference {worst:e} (now proj {dp:e}, model {dm:e})", all + 1, bad);
                }
            });
            g
        }
        (Some(c), _) => c,
        (None, _) => read_gl(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rotation_about_y_by_90_degrees_turns_x_into_minus_z() {
        let r = rotation(90.0, 0.0, 1.0, 0.0);
        // column 0 (the image of the x axis) is (0, 0, -1)
        assert!(r[0].abs() < 1e-6 && r[1] == 0.0 && (r[2] + 1.0).abs() < 1e-6);
        // column 2 (the image of z) is (1, 0, 0)
        assert!((r[8] - 1.0).abs() < 1e-6 && r[9] == 0.0 && r[10].abs() < 1e-6);
    }

    #[test]
    fn translate_then_rotate_is_the_product_in_that_order() {
        // (glTranslatef(1, 2, 3); glRotatef(90, 0, 0, 1)) maps a point p to T * R * p
        begin(IDENTITY);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let m = &mut s.mv;
            for row in 0..4 {
                m[12 + row] += m[row] + m[4 + row] * 2.0 + m[8 + row] * 3.0;
            }
            s.mv = mul(&s.mv, &rotation(90.0, 0.0, 0.0, 1.0));
        });
        let m = STATE.with(|s| s.borrow().mv);
        // p = (1, 0, 0) -> R p = (0, 1, 0) -> + (1, 2, 3)
        let p = [1.0f64, 0.0, 0.0, 1.0];
        let out: Vec<f64> = (0..4).map(|row| (0..4).map(|k| m[k * 4 + row] * p[k]).sum()).collect();
        assert!((out[0] - 1.0).abs() < 1e-9 && (out[1] - 3.0).abs() < 1e-9 && (out[2] - 3.0).abs() < 1e-9, "{out:?}");
        end();
        assert!(current().is_some());
    }

    #[test]
    fn nothing_is_recorded_outside_the_camera_set_up() {
        STATE.with(|s| *s.borrow_mut() = State { proj: IDENTITY, mv: IDENTITY64, recording: false, valid: false });
        with_recording(|s| s.mv[12] = 5.0);
        assert!(STATE.with(|s| s.borrow().mv[12]) == 0.0);
        assert!(current().is_none());
    }
}
