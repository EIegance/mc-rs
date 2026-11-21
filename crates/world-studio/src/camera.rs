//! The 3D preview's camera (WG-B3): orbit around a target, free fly, and a fixed isometric preset (orthographic, 45 degrees
//! around and 30 degrees down). The isometric mode is the one the builder's live slice will use, so it has no perspective and
//! rotates only in quarter turns.
//!
//! Render space is the preview region in blocks: x and z from the region's corner, y as in the world.

pub type Mat4 = [f32; 16];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CamMode {
    Orbit,
    Fly,
    Iso,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub mode: CamMode,
    /// Orbit and isometric: the point looked at.
    pub target: [f32; 3],
    /// Radians; 0 looks toward -z (north), increasing turns toward +x.
    pub yaw: f32,
    /// Radians; negative looks down.
    pub pitch: f32,
    /// Orbit: distance to the target.
    pub dist: f32,
    /// Fly: the eye.
    pub eye: [f32; 3],
    /// Isometric: half the visible height in blocks.
    pub iso_half: f32,
    /// Isometric: quarter turns.
    pub iso_turns: i32,
    /// The side of the framed area in blocks (the clip planes, the fog and the box fit use it).
    pub width: f32,
}

pub const ISO_PITCH: f32 = -30.0 * std::f32::consts::PI / 180.0;
pub const ISO_YAW: f32 = 45.0 * std::f32::consts::PI / 180.0;

impl Camera {
    /// A camera that frames a region of `width` blocks centred at (`width / 2`, `y`, `width / 2`).
    pub fn framing(mode: CamMode, width: f32) -> Self {
        let c = [width / 2.0, 64.0, width / 2.0];
        let mut cam = Self {
            mode,
            target: c,
            yaw: 35.0f32.to_radians(),
            pitch: -35.0f32.to_radians(),
            dist: width * 1.15 + 60.0,
            eye: c,
            iso_half: width * 0.55 + 30.0,
            iso_turns: 0,
            width,
        };
        cam.eye = cam.orbit_eye();
        cam.set_mode(mode);
        cam
    }

    /// Frames a tall preview (WG-D7, `top` = the world top the config makes terrain for): looks higher up and from further away. Nothing
    /// changes for a vanilla-height config (`top` 256 or less).
    pub fn lift(&mut self, top: i32) {
        if top > 256 {
            let up = (top - 128) as f32;
            self.target[1] = 64.0 + up * 0.3;
            self.dist += up * 0.35;
            self.iso_half += up * 0.2;
            self.eye = self.orbit_eye();
        }
    }

    /// Frames a preview that has the deep layer (WG-D8) under it: `bias` rows (128) lie below world y 0, so the target moves down with them
    /// and the view backs off a little. Nothing changes for `bias` 0.
    pub fn drop_for_deep(&mut self, bias: i32) {
        if bias > 0 {
            self.target[1] += bias as f32 * 0.5;
            self.dist += bias as f32 * 0.6;
            self.iso_half += bias as f32 * 0.3;
            self.eye = self.orbit_eye();
        }
    }

    /// E6: frames the meshed area's real vertical range `y0..y1` (rows): the target goes to the middle of it, the orbit distance fits the
    /// bounding sphere and the isometric zoom the projected box. Replaces the fixed `lift` / `drop_for_deep` guesses once the meshes exist.
    /// The fly camera keeps where it is.
    pub fn fit_box(&mut self, y0: f32, y1: f32, iso_scale: f32) {
        if self.mode == CamMode::Fly {
            return;
        }
        let (w, h) = (self.width, (y1 - y0).max(8.0));
        self.target[1] = y0 + h * 0.5;
        let r = 0.5 * (2.0 * w * w + h * h).sqrt();
        self.dist = r * 1.45 + 20.0;
        self.iso_half = 0.5 * (h * 0.866 + w * std::f32::consts::SQRT_2 * 0.5) * 1.15 * iso_scale;
        self.eye = self.orbit_eye();
    }

    /// The distance from the eye to the point looked at (the framed area's middle for the fly camera).
    fn eye_dist(&self) -> f32 {
        let (e, _, _) = self.view();
        let d = sub(e, self.target);
        dot(d, d).sqrt()
    }

    /// E4: the perspective clip planes. The near plane grows with the distance (0.3 gave about 0.08 block of depth resolution at 650 blocks
    /// with 24 bits and 0.2 at 1000: snow layers, rails and shorelines flickered), the far plane is fitted to the area behind the target.
    pub fn clip_planes(&self) -> (f32, f32) {
        let d = self.eye_dist();
        let near = if self.mode == CamMode::Fly { (d / 200.0).clamp(0.3, 1.0) } else { (d / 200.0).clamp(0.3, 8.0) };
        let far = (d + self.width * 1.2).clamp(100.0, 6000.0);
        (near, far)
    }

    /// Distance fog `(start, end)` from the eye in blocks; none for the orthographic view.
    pub fn fog_range(&self) -> Option<(f32, f32)> {
        if self.mode == CamMode::Iso {
            return None;
        }
        let d = self.eye_dist();
        let ext = self.width * 0.7;
        Some((d, d + ext * 2.2))
    }

    pub fn fwd(yaw: f32, pitch: f32) -> [f32; 3] {
        [yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()]
    }

    fn orbit_eye(&self) -> [f32; 3] {
        let f = Self::fwd(self.yaw, self.pitch);
        [self.target[0] - f[0] * self.dist, self.target[1] - f[1] * self.dist, self.target[2] - f[2] * self.dist]
    }

    /// Where the camera is and which way it looks (yaw, pitch) in the current mode.
    pub fn view(&self) -> ([f32; 3], f32, f32) {
        match self.mode {
            CamMode::Orbit => (self.orbit_eye(), self.yaw, self.pitch),
            CamMode::Fly => (self.eye, self.yaw, self.pitch),
            CamMode::Iso => {
                let yaw = ISO_YAW + self.iso_turns as f32 * std::f32::consts::FRAC_PI_2;
                let f = Self::fwd(yaw, ISO_PITCH);
                let d = 1500.0;
                ([self.target[0] - f[0] * d, self.target[1] - f[1] * d, self.target[2] - f[2] * d], yaw, ISO_PITCH)
            }
        }
    }

    /// Switches mode keeping what is being looked at (the fly camera starts where the orbit camera was).
    pub fn set_mode(&mut self, mode: CamMode) {
        if mode == CamMode::Fly && self.mode != CamMode::Fly {
            let (e, y, p) = self.view();
            self.eye = e;
            self.yaw = y;
            self.pitch = p;
        }
        if mode == CamMode::Orbit && self.mode == CamMode::Fly {
            // orbit the point the fly camera looks at, at the same distance
            let f = Self::fwd(self.yaw, self.pitch);
            let d = self.dist.max(20.0);
            self.target = [self.eye[0] + f[0] * d, self.eye[1] + f[1] * d, self.eye[2] + f[2] * d];
        }
        self.mode = mode;
    }

    pub fn mvp(&self, aspect: f32) -> Mat4 {
        self.mvp_far(aspect, 0.0)
    }

    /// [`Camera::mvp`] with the far plane at least `far_min` blocks away (ST-VK: the far field is drawn beyond the framed area).
    pub fn mvp_far(&self, aspect: f32, far_min: f32) -> Mat4 {
        let (view, proj) = self.view_proj_far(aspect, far_min);
        mul(&proj, &view)
    }

    /// The view and the projection matrix [`Camera::mvp_far`] multiplies (OpenGL convention, column major): the particle pass takes them apart.
    pub fn view_proj_far(&self, aspect: f32, far_min: f32) -> (Mat4, Mat4) {
        let (eye, yaw, pitch) = self.view();
        let f = Self::fwd(yaw, pitch);
        let at = [eye[0] + f[0], eye[1] + f[1], eye[2] + f[2]];
        let view = look_at(eye, at, [0.0, 1.0, 0.0]);
        let proj = match self.mode {
            CamMode::Iso => {
                let h = self.iso_half.max(4.0);
                ortho(-h * aspect, h * aspect, -h, h, 200.0, 4000.0)
            }
            _ => {
                let (near, far) = self.clip_planes();
                perspective(60.0f32.to_radians(), aspect, near, far.max(far_min))
            }
        };
        (view, proj)
    }

    /// Mouse drag with the primary button: orbit / look / pan (isometric).
    pub fn drag(&mut self, dx: f32, dy: f32) {
        match self.mode {
            CamMode::Orbit | CamMode::Fly => {
                self.yaw += dx * 0.008;
                self.pitch = (self.pitch + dy * -0.008).clamp(-1.55, 1.55);
                if self.mode == CamMode::Orbit {
                    self.pitch = self.pitch.min(-0.02);
                }
            }
            CamMode::Iso => self.pan(dx, dy),
        }
    }

    /// Move the view sideways and up/down on screen (orbit target, iso target, fly eye).
    pub fn pan(&mut self, dx: f32, dy: f32) {
        let (_, yaw, pitch) = self.view();
        let right = [yaw.cos(), 0.0, yaw.sin()];
        let up = [-yaw.sin() * pitch.sin(), pitch.cos(), yaw.cos() * pitch.sin()];
        let scale = match self.mode {
            CamMode::Iso => self.iso_half / 300.0,
            CamMode::Orbit => self.dist / 700.0,
            CamMode::Fly => 0.15,
        };
        let p = if self.mode == CamMode::Fly { &mut self.eye } else { &mut self.target };
        for i in 0..3 {
            p[i] += (-right[i] * dx + up[i] * dy) * scale;
        }
    }

    /// Mouse wheel: dolly / zoom.
    pub fn zoom(&mut self, scroll: f32) {
        let k = (-scroll * 0.0015).exp();
        match self.mode {
            CamMode::Orbit => self.dist = (self.dist * k).clamp(6.0, 2500.0),
            CamMode::Iso => self.iso_half = (self.iso_half * k).clamp(6.0, 900.0),
            CamMode::Fly => {
                let f = Self::fwd(self.yaw, self.pitch);
                let step = scroll * 0.25;
                for (e, d) in self.eye.iter_mut().zip(f) {
                    *e += d * step;
                }
            }
        }
    }

    /// Fly keys: forward / right / up in units of "per second", `fast` for shift.
    pub fn fly(&mut self, dt: f32, forward: f32, right: f32, up: f32, fast: bool) {
        if self.mode != CamMode::Fly {
            return;
        }
        let speed = if fast { 90.0 } else { 24.0 } * dt;
        let f = Self::fwd(self.yaw, self.pitch);
        let r = [self.yaw.cos(), 0.0, self.yaw.sin()];
        for ((e, d), s) in self.eye.iter_mut().zip(f).zip(r) {
            *e += (d * forward + s * right) * speed;
        }
        self.eye[1] += up * speed;
    }

    pub fn rotate_iso(&mut self, turns: i32) {
        self.iso_turns = (self.iso_turns + turns).rem_euclid(4);
    }

    /// Shifts the whole camera (the region's corner moved).
    pub fn translate(&mut self, d: [f32; 3]) {
        for (t, d) in self.target.iter_mut().zip(d) {
            *t += d;
        }
        for (e, d) in self.eye.iter_mut().zip(d) {
            *e += d;
        }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn look_at(eye: [f32; 3], at: [f32; 3], up: [f32; 3]) -> Mat4 {
    let f = norm(sub(at, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [s[0], u[0], -f[0], 0.0, s[1], u[1], -f[1], 0.0, s[2], u[2], -f[2], 0.0, -dot(s, eye), -dot(u, eye), dot(f, eye), 1.0]
}

pub fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let t = 1.0 / (fovy / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = t / aspect;
    m[5] = t;
    m[10] = (far + near) / (near - far);
    m[11] = -1.0;
    m[14] = 2.0 * far * near / (near - far);
    m
}

pub fn ortho(l: f32, r: f32, b: f32, t: f32, near: f32, far: f32) -> Mat4 {
    let mut m = [0.0; 16];
    m[0] = 2.0 / (r - l);
    m[5] = 2.0 / (t - b);
    m[10] = -2.0 / (far - near);
    m[12] = -(r + l) / (r - l);
    m[13] = -(t + b) / (t - b);
    m[14] = -(far + near) / (far - near);
    m[15] = 1.0;
    m
}

/// `a * b` (column-major).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum();
        }
    }
    o
}

/// A point to clip space (x, y, z, w).
pub fn project(m: &Mat4, p: [f32; 3]) -> [f32; 4] {
    let mut o = [0.0; 4];
    for (r, v) in o.iter_mut().enumerate() {
        *v = m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
    }
    o
}

/// Whether an axis-aligned box is entirely outside the view volume.
#[cfg(test)]
pub fn box_outside(m: &Mat4, min: [f32; 3], max: [f32; 3]) -> bool {
    let mut out = [true; 6];
    for i in 0..8 {
        let p = [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
        let c = project(m, p);
        let w = c[3];
        out[0] &= c[0] < -w;
        out[1] &= c[0] > w;
        out[2] &= c[1] < -w;
        out[3] &= c[1] > w;
        out[4] &= c[2] < -w;
        out[5] &= c[2] > w;
    }
    out.iter().any(|&o| o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ndc(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
        let c = project(m, p);
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    }

    #[test]
    fn the_target_is_at_the_centre_of_the_screen_in_every_mode() {
        for mode in [CamMode::Orbit, CamMode::Iso, CamMode::Fly] {
            let cam = Camera::framing(mode, 256.0);
            let t = match mode {
                CamMode::Fly => {
                    let (e, y, p) = cam.view();
                    let f = Camera::fwd(y, p);
                    [e[0] + f[0] * 100.0, e[1] + f[1] * 100.0, e[2] + f[2] * 100.0]
                }
                _ => cam.target,
            };
            let n = ndc(&cam.mvp(1.5), t);
            assert!(n[0].abs() < 1e-3 && n[1].abs() < 1e-3, "{mode:?}: {n:?}");
            assert!(n[2] > -1.0 && n[2] < 1.0, "{mode:?} depth {n:?}");
        }
    }

    #[test]
    fn isometric_is_orthographic_and_45_by_30() {
        let mut cam = Camera::framing(CamMode::Iso, 256.0);
        cam.target = [100.0, 60.0, 100.0];
        let m = cam.mvp(1.0);
        // the camera looks north-east: +x goes right and away (up the screen), +z right and toward the viewer, by equal amounts
        let a = ndc(&m, [100.0, 60.0, 100.0]);
        let px = ndc(&m, [110.0, 60.0, 100.0]);
        let pz = ndc(&m, [100.0, 60.0, 110.0]);
        assert!(((px[0] - a[0]) - (pz[0] - a[0])).abs() < 1e-4 && px[0] > a[0]);
        assert!(((px[1] - a[1]) + (pz[1] - a[1])).abs() < 1e-4 && px[1] > a[1]);
        // the same step far away is the same size: no perspective
        let far = ndc(&m, [10.0, 60.0, 10.0]);
        let far_px = ndc(&m, [20.0, 60.0, 10.0]);
        assert!(((far_px[0] - far[0]) - (px[0] - a[0])).abs() < 1e-4);
        // a block-high step goes up the screen by cos(30 degrees) of its length; ground steps by sin(30) * 0.707 each way
        let up = ndc(&m, [100.0, 70.0, 100.0]);
        let ratio = (up[1] - a[1]) / (px[1] - a[1]).abs();
        assert!((ratio - (30.0f32.to_radians().cos() / (30.0f32.to_radians().sin() * std::f32::consts::FRAC_1_SQRT_2))).abs() < 1e-3, "{ratio}");
    }

    #[test]
    fn iso_turns_wrap_and_orbit_keeps_its_distance() {
        let mut cam = Camera::framing(CamMode::Iso, 128.0);
        cam.rotate_iso(-1);
        assert_eq!(cam.iso_turns, 3);
        cam.rotate_iso(2);
        assert_eq!(cam.iso_turns, 1);
        let mut o = Camera::framing(CamMode::Orbit, 128.0);
        for _ in 0..20 {
            o.drag(13.0, -7.0);
            let (e, _, _) = o.view();
            let d = ((e[0] - o.target[0]).powi(2) + (e[1] - o.target[1]).powi(2) + (e[2] - o.target[2]).powi(2)).sqrt();
            assert!((d - o.dist).abs() < 1e-2);
        }
    }

    #[test]
    fn fly_moves_along_the_view_and_only_in_fly_mode() {
        let mut cam = Camera::framing(CamMode::Orbit, 128.0);
        let before = cam.eye;
        cam.fly(1.0, 1.0, 0.0, 0.0, false);
        assert_eq!(cam.eye, before, "ignored outside fly mode");
        cam.set_mode(CamMode::Fly);
        let e0 = cam.eye;
        cam.fly(1.0, 1.0, 0.0, 0.0, false);
        let f = Camera::fwd(cam.yaw, cam.pitch);
        assert!((cam.eye[0] - e0[0] - f[0] * 24.0).abs() < 1e-3);
    }

    #[test]
    fn a_box_behind_the_camera_is_outside_and_the_target_box_is_not() {
        let cam = Camera::framing(CamMode::Orbit, 256.0);
        let m = cam.mvp(1.0);
        assert!(!box_outside(&m, [120.0, 50.0, 120.0], [136.0, 70.0, 136.0]));
        let (e, y, p) = cam.view();
        let f = Camera::fwd(y, p);
        let b = [e[0] - f[0] * 100.0, e[1] - f[1] * 100.0, e[2] - f[2] * 100.0];
        assert!(box_outside(&m, [b[0] - 2.0, b[1] - 2.0, b[2] - 2.0], [b[0] + 2.0, b[1] + 2.0, b[2] + 2.0]));
    }
}
