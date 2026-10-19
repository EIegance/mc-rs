//! Fixed-function lighting, the material (with `glColorMaterial`) and texture-coordinate generation: the state the game sets (`Lighting.turnOn`,
//! the end portal's `glTexGen`), and the numbers the vertex stage of `emu.wgsl` computes with. Pure; the CPU `shade` function is the reference
//! the shader repeats (tests pin it, and the device tests compare pixels with it).
//!
//! What is lit: `emission + model ambient x ambient + sum over the enabled lights (light ambient x ambient + max(n . L, 0) x light diffuse x diffuse)`,
//! clamped, with the alpha of the diffuse material; one side, directional lights (or positional ones without attenuation), no specular (the game
//! sets the specular of light and material to zero). The normal goes through the inverse transpose of the modelview matrix at the draw, then
//! `GL_NORMALIZE` normalises it or `GL_RESCALE_NORMAL` scales it by `1 / |third row of the inverse|`.

use super::glenum as g;
use super::matrix::Mat4;

/// Lights GL has; the shader evaluates the first [`SHADER_LIGHTS`] (the game uses `GL_LIGHT0` and `GL_LIGHT1`).
pub const MAX_LIGHTS: usize = 8;
pub const SHADER_LIGHTS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// In eye space: transformed by the modelview matrix of the `glLight(GL_POSITION)` call.
    pub position: [f32; 4],
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
}

impl Light {
    /// GL's initial values: light 0 is white, the others black.
    pub fn initial(index: usize) -> Light {
        let c = if index == 0 { [1.0; 4] } else { [0.0, 0.0, 0.0, 1.0] };
        Light { position: [0.0, 0.0, 1.0, 0.0], ambient: [0.0, 0.0, 0.0, 1.0], diffuse: c, specular: c }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub emission: [f32; 4],
    pub shininess: f32,
}

impl Default for Material {
    fn default() -> Material {
        Material { ambient: [0.2, 0.2, 0.2, 1.0], diffuse: [0.8, 0.8, 0.8, 1.0], specular: [0.0, 0.0, 0.0, 1.0], emission: [0.0, 0.0, 0.0, 1.0], shininess: 0.0 }
    }
}

/// Which material parameters follow the current colour while `GL_COLOR_MATERIAL` is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tracks {
    pub ambient: bool,
    pub diffuse: bool,
    pub specular: bool,
    pub emission: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    pub lights: [Light; MAX_LIGHTS],
    pub model_ambient: [f32; 4],
    pub material: Material,
    /// `glColorMaterial(face, mode)`.
    pub cm_face: u32,
    pub cm_mode: u32,
}

impl Default for Lighting {
    fn default() -> Lighting {
        Lighting {
            lights: std::array::from_fn(Light::initial),
            model_ambient: [0.2, 0.2, 0.2, 1.0],
            material: Material::default(),
            cm_face: g::FRONT_AND_BACK,
            cm_mode: g::AMBIENT_AND_DIFFUSE,
        }
    }
}

impl Lighting {
    /// The parameters `GL_COLOR_MATERIAL` ties to the colour (the front material is the one a one-sided light uses).
    pub fn tracks(&self) -> Tracks {
        if self.cm_face == g::BACK {
            return Tracks::default();
        }
        Tracks {
            ambient: matches!(self.cm_mode, g::AMBIENT | g::AMBIENT_AND_DIFFUSE),
            diffuse: matches!(self.cm_mode, g::DIFFUSE | g::AMBIENT_AND_DIFFUSE),
            specular: self.cm_mode == g::SPECULAR,
            emission: self.cm_mode == g::EMISSION,
        }
    }

    /// With `GL_COLOR_MATERIAL` on, the tracked parameters take the colour (at every `glColor`, and when the capability or the mode is set).
    pub fn track_color(&mut self, c: [f32; 4]) {
        let t = self.tracks();
        if t.ambient {
            self.material.ambient = c;
        }
        if t.diffuse {
            self.material.diffuse = c;
        }
        if t.specular {
            self.material.specular = c;
        }
        if t.emission {
            self.material.emission = c;
        }
    }

    /// `glLightfv`. `mv` is the modelview matrix now (a position is stored in eye space). False for a parameter that is not drawn (spot light,
    /// attenuation) or a light that does not exist.
    pub fn set_light(&mut self, light: u32, pname: u32, v: [f32; 4], mv: &Mat4) -> bool {
        let Some(l) = light.checked_sub(g::LIGHT0).and_then(|i| self.lights.get_mut(i as usize)) else { return false };
        match pname {
            g::AMBIENT => l.ambient = v,
            g::DIFFUSE => l.diffuse = v,
            g::SPECULAR => l.specular = v,
            g::POSITION => l.position = mv.transform(v),
            _ => return false,
        }
        true
    }

    /// `glGetLightfv`.
    pub fn get_light(&self, light: u32, pname: u32) -> Option<[f32; 4]> {
        let l = self.lights.get(light.checked_sub(g::LIGHT0)? as usize)?;
        Some(match pname {
            g::AMBIENT => l.ambient,
            g::DIFFUSE => l.diffuse,
            g::SPECULAR => l.specular,
            g::POSITION => l.position,
            _ => return None,
        })
    }

    /// `glGetMaterialfv` for the front material.
    pub fn get_material(&self, pname: u32) -> Option<[f32; 4]> {
        let m = &self.material;
        Some(match pname {
            g::AMBIENT => m.ambient,
            g::DIFFUSE => m.diffuse,
            g::SPECULAR => m.specular,
            g::EMISSION => m.emission,
            g::SHININESS => [m.shininess, 0.0, 0.0, 0.0],
            _ => return None,
        })
    }

    /// The values the vertex stage reads. `enabled` has bit `i` set for `GL_LIGHTi` on; lights beyond the shader's are summed into the
    /// ambient only when they are on (their diffuse is not drawn: the caller reports it).
    pub fn uniform(&self, enabled: u8, mv: &Mat4) -> LightingUniform {
        let (nrm, scale) = normal_matrix(mv).unwrap_or(([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1.0));
        let mut amb = [self.model_ambient[0], self.model_ambient[1], self.model_ambient[2], 1.0];
        for (i, l) in self.lights.iter().enumerate() {
            if enabled & (1 << i) != 0 {
                for (a, l) in amb.iter_mut().zip(l.ambient).take(3) {
                    *a += l;
                }
            }
        }
        let mut lights = [[[0.0f32; 4]; 2]; SHADER_LIGHTS];
        for (i, out) in lights.iter_mut().enumerate() {
            if enabled & (1 << i) != 0 {
                *out = [self.lights[i].position, self.lights[i].diffuse];
            }
        }
        LightingUniform {
            nrm: [[nrm[0][0], nrm[0][1], nrm[0][2], scale], [nrm[1][0], nrm[1][1], nrm[1][2], 0.0], [nrm[2][0], nrm[2][1], nrm[2][2], 0.0]],
            lit_amb: amb,
            mat_amb: self.material.ambient,
            mat_dif: self.material.diffuse,
            mat_emis: self.material.emission,
            lights,
        }
    }
}

/// The lighting block of the uniform buffer (see `draw.rs` for the offsets).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightingUniform {
    /// Rows of the inverse of the modelview's upper 3x3 (`n_eye = n.x * row0 + n.y * row1 + n.z * row2`); `[0][3]` is the rescale factor.
    pub nrm: [[f32; 4]; 3],
    /// Model ambient plus the ambient of the lights that are on.
    pub lit_amb: [f32; 4],
    pub mat_amb: [f32; 4],
    pub mat_dif: [f32; 4],
    pub mat_emis: [f32; 4],
    /// Per light: eye-space position (w = 0: a direction) and diffuse colour (zero when the light is off).
    pub lights: [[[f32; 4]; 2]; SHADER_LIGHTS],
}

/// The rows of the inverse of the upper-left 3x3 of `mv` and the `GL_RESCALE_NORMAL` factor; `None` when it is singular.
pub fn normal_matrix(mv: &Mat4) -> Option<([[f32; 3]; 3], f32)> {
    // a[i][j]: row i, column j of the 3x3 (the matrix is column-major)
    let a = |i: usize, j: usize| f64::from(mv.0[j * 4 + i]);
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0)) + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let d = 1.0 / det;
    let q = [
        [(a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) * d, (a(0, 2) * a(2, 1) - a(0, 1) * a(2, 2)) * d, (a(0, 1) * a(1, 2) - a(0, 2) * a(1, 1)) * d],
        [(a(1, 2) * a(2, 0) - a(1, 0) * a(2, 2)) * d, (a(0, 0) * a(2, 2) - a(0, 2) * a(2, 0)) * d, (a(0, 2) * a(1, 0) - a(0, 0) * a(1, 2)) * d],
        [(a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0)) * d, (a(0, 1) * a(2, 0) - a(0, 0) * a(2, 1)) * d, (a(0, 0) * a(1, 1) - a(0, 1) * a(1, 0)) * d],
    ];
    let len = (q[2][0] * q[2][0] + q[2][1] * q[2][1] + q[2][2] * q[2][2]).sqrt();
    let scale = if len > 0.0 { (1.0 / len) as f32 } else { 1.0 };
    let f = |r: usize| [q[r][0] as f32, q[r][1] as f32, q[r][2] as f32];
    Some(([f(0), f(1), f(2)], scale))
}

/// The flag bits of the shader (`state.rs` `FLAG_*`): the lighting part.
pub fn light_flags(lighting: bool, tracks: Tracks, color_material: bool, normalize: bool, rescale: bool) -> u32 {
    use super::state::*;
    if !lighting {
        return 0;
    }
    let mut f = FLAG_LIGHTING;
    if color_material {
        if tracks.ambient {
            f |= FLAG_CM_AMBIENT;
        }
        if tracks.diffuse {
            f |= FLAG_CM_DIFFUSE;
        }
        if tracks.emission {
            f |= FLAG_CM_EMISSION;
        }
    }
    if normalize {
        f |= FLAG_NORMALIZE;
    } else if rescale {
        f |= FLAG_RESCALE;
    }
    f
}

/// What the vertex stage does for a lit vertex: `base` is the colour (vertex or current), `n` the object-space normal, `eye` the eye-space
/// position. The WGSL `lit` function repeats this line by line.
pub fn shade(u: &LightingUniform, flags: u32, base: [f32; 4], n: [f32; 3], eye: [f32; 4]) -> [f32; 4] {
    use super::state::*;
    let mut ne = [0.0f32; 3];
    for (c, o) in ne.iter_mut().enumerate() {
        *o = n[0] * u.nrm[0][c] + n[1] * u.nrm[1][c] + n[2] * u.nrm[2][c];
    }
    let len = (ne[0] * ne[0] + ne[1] * ne[1] + ne[2] * ne[2]).sqrt();
    if flags & FLAG_NORMALIZE != 0 {
        if len > 0.0 {
            ne = [ne[0] / len, ne[1] / len, ne[2] / len];
        }
    } else if flags & FLAG_RESCALE != 0 {
        ne = [ne[0] * u.nrm[0][3], ne[1] * u.nrm[0][3], ne[2] * u.nrm[0][3]];
    }
    let amb = if flags & FLAG_CM_AMBIENT != 0 { base } else { u.mat_amb };
    let dif = if flags & FLAG_CM_DIFFUSE != 0 { base } else { u.mat_dif };
    let emis = if flags & FLAG_CM_EMISSION != 0 { base } else { u.mat_emis };
    let mut c = [0.0f32; 3];
    for i in 0..3 {
        c[i] = emis[i] + u.lit_amb[i] * amb[i];
    }
    for l in &u.lights {
        let (p, d) = (l[0], l[1]);
        let mut v = [p[0], p[1], p[2]];
        if p[3] != 0.0 {
            v = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
        }
        let vl = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if vl > 0.0 {
            v = [v[0] / vl, v[1] / vl, v[2] / vl];
        }
        let nl = (ne[0] * v[0] + ne[1] * v[1] + ne[2] * v[2]).max(0.0);
        for i in 0..3 {
            c[i] += nl * d[i] * dif[i];
        }
    }
    [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0), dif[3].clamp(0.0, 1.0)]
}

/// `glTexGen` for the four coordinates of texture unit 0 (the end portal's).
#[derive(Clone, Debug, PartialEq)]
pub struct TexGen {
    /// `GL_EYE_LINEAR` or `GL_OBJECT_LINEAR` per coordinate (S, T, R, Q).
    pub mode: [u32; 4],
    pub object_plane: [[f32; 4]; 4],
    /// Stored in eye space: the plane given, times the inverse of the modelview matrix of that call.
    pub eye_plane: [[f32; 4]; 4],
}

impl Default for TexGen {
    fn default() -> TexGen {
        let planes = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0; 4], [0.0; 4]];
        TexGen { mode: [g::EYE_LINEAR; 4], object_plane: planes, eye_plane: planes }
    }
}

/// The index of a texture coordinate enumerant (`GL_S` ... `GL_Q`).
pub fn coord_index(coord: u32) -> Option<usize> {
    match coord {
        g::S => Some(0),
        g::T => Some(1),
        g::R => Some(2),
        g::Q => Some(3),
        _ => None,
    }
}

impl TexGen {
    /// `glTexGeni(coord, GL_TEXTURE_GEN_MODE, mode)`; false for a mode that is not drawn (sphere map, reflection ...).
    pub fn set_mode(&mut self, coord: u32, mode: u32) -> bool {
        let Some(i) = coord_index(coord) else { return false };
        if mode != g::EYE_LINEAR && mode != g::OBJECT_LINEAR {
            return false;
        }
        self.mode[i] = mode;
        true
    }

    /// `glTexGenfv(coord, GL_OBJECT_PLANE | GL_EYE_PLANE, plane)`.
    pub fn set_plane(&mut self, coord: u32, pname: u32, plane: [f32; 4], mv: &Mat4) -> bool {
        let Some(i) = coord_index(coord) else { return false };
        match pname {
            g::OBJECT_PLANE => self.object_plane[i] = plane,
            g::EYE_PLANE => {
                self.eye_plane[i] = match mv.inverse() {
                    // the row vector times the inverse: entry j is the plane dotted with column j
                    Some(inv) => std::array::from_fn(|j| (0..4).map(|k| plane[k] * inv.0[j * 4 + k]).sum()),
                    None => plane,
                }
            }
            _ => return false,
        }
        true
    }

    /// The shader flags: enabled (from `GL_TEXTURE_GEN_*`) and eye-linear per coordinate.
    pub fn flags(&self, enabled: [bool; 4]) -> u32 {
        use super::state::*;
        let mut f = 0;
        for (i, on) in enabled.into_iter().enumerate() {
            if on {
                f |= FLAG_TEXGEN_S << i;
                if self.mode[i] == g::EYE_LINEAR {
                    f |= FLAG_TEXGEN_EYE_S << i;
                }
            }
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::state::*;

    fn close(a: [f32; 4], b: [f32; 4]) {
        for i in 0..4 {
            assert!((a[i] - b[i]).abs() < 1e-5, "{a:?} != {b:?}");
        }
    }

    /// The vanilla `Lighting.turnOn` set-up: two directional lights, model ambient 0.4, white-ish diffuse 0.6.
    fn vanilla(mv: &Mat4) -> (Lighting, u8) {
        let mut l = Lighting { model_ambient: [0.4, 0.4, 0.4, 1.0], ..Lighting::default() };
        for (i, dir) in [[0.2f32, 1.0, -0.7, 0.0], [-0.2, 1.0, 0.7, 0.0]].into_iter().enumerate() {
            let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
            let d = [dir[0] / len, dir[1] / len, dir[2] / len, 0.0];
            let id = g::LIGHT0 + i as u32;
            assert!(l.set_light(id, g::POSITION, d, mv));
            assert!(l.set_light(id, g::DIFFUSE, [0.6, 0.6, 0.6, 1.0], mv));
            assert!(l.set_light(id, g::AMBIENT, [0.0, 0.0, 0.0, 1.0], mv));
            assert!(l.set_light(id, g::SPECULAR, [0.0, 0.0, 0.0, 1.0], mv));
        }
        (l, 0b11)
    }

    fn flags_cm(rescale: bool) -> u32 {
        let l = Lighting::default();
        light_flags(true, l.tracks(), true, false, rescale)
    }

    #[test]
    fn the_initial_state_is_gls() {
        let l = Lighting::default();
        assert_eq!(l.lights[0].diffuse, [1.0; 4]);
        assert_eq!(l.lights[1].diffuse, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(l.lights[0].position, [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(l.model_ambient, [0.2, 0.2, 0.2, 1.0]);
        assert_eq!(l.material.ambient, [0.2, 0.2, 0.2, 1.0]);
        assert_eq!(l.material.diffuse, [0.8, 0.8, 0.8, 1.0]);
        assert_eq!((l.cm_face, l.cm_mode), (g::FRONT_AND_BACK, g::AMBIENT_AND_DIFFUSE));
        assert_eq!(TexGen::default().mode, [g::EYE_LINEAR; 4]);
    }

    #[test]
    fn a_position_is_stored_in_eye_space() {
        let mut l = Lighting::default();
        // a rotation by 90 degrees about z turns the direction +x into +y
        let mv = Mat4::rotate(90.0, 0.0, 0.0, 1.0);
        assert!(l.set_light(g::LIGHT0 + 1, g::POSITION, [1.0, 0.0, 0.0, 0.0], &mv));
        close(l.lights[1].position, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(l.get_light(g::LIGHT0 + 1, g::POSITION), Some(l.lights[1].position));
        // a spot cone and a light that does not exist are refused
        assert!(!l.set_light(g::LIGHT0, g::SPOT_CUTOFF, [45.0; 4], &mv));
        assert!(!l.set_light(g::LIGHT0 + 8, g::DIFFUSE, [1.0; 4], &mv));
        assert_eq!(l.get_light(g::LIGHT0 + 9, g::DIFFUSE), None);
    }

    #[test]
    fn colour_material_makes_the_tracked_parameters_follow_the_colour() {
        let mut l = Lighting::default();
        assert_eq!(l.tracks(), Tracks { ambient: true, diffuse: true, specular: false, emission: false });
        l.track_color([0.1, 0.2, 0.3, 0.4]);
        assert_eq!(l.material.ambient, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(l.material.diffuse, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(l.material.emission, [0.0, 0.0, 0.0, 1.0]);
        l.cm_mode = g::EMISSION;
        l.track_color([1.0, 0.0, 0.0, 1.0]);
        assert_eq!(l.material.emission, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(l.material.diffuse, [0.1, 0.2, 0.3, 0.4]);
        // the back material is not the one a one-sided light reads
        l.cm_face = g::BACK;
        assert_eq!(l.tracks(), Tracks::default());
        assert_eq!(l.get_material(g::SHININESS), Some([0.0; 4]));
        assert_eq!(l.get_material(0x1234), None);
    }

    #[test]
    fn the_normal_matrix_of_a_rotation_is_the_rotation() {
        let (rows, scale) = normal_matrix(&Mat4::rotate(90.0, 0.0, 0.0, 1.0)).unwrap();
        // n_eye = n.x * row0 + n.y * row1 + n.z * row2: +x goes to +y
        let ne: Vec<f32> = (0..3).map(|c| rows[0][c]).collect();
        assert!((ne[0]).abs() < 1e-6 && (ne[1] - 1.0).abs() < 1e-6 && ne[2].abs() < 1e-6, "{ne:?}");
        assert!((scale - 1.0).abs() < 1e-6);
        assert!(normal_matrix(&Mat4::scale(1.0, 0.0, 1.0)).is_none());
    }

    #[test]
    fn rescale_undoes_a_uniform_scale_and_a_normal_stays_a_normal_under_non_uniform_scale() {
        // a uniform scale by 2: the inverse transpose shrinks the normal to 1/2, rescale brings it back to 1
        let (rows, scale) = normal_matrix(&Mat4::scale(2.0, 2.0, 2.0)).unwrap();
        assert!((rows[0][0] - 0.5).abs() < 1e-6);
        assert!((scale - 2.0).abs() < 1e-5);
        // a non-uniform scale (1, 2, 1) leaves a normal along y shorter (1/2) and along x unchanged
        let (rows, _) = normal_matrix(&Mat4::scale(1.0, 2.0, 1.0)).unwrap();
        assert!((rows[1][1] - 0.5).abs() < 1e-6 && (rows[0][0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_face_towards_a_light_is_brighter_than_one_away() {
        let id = Mat4::IDENTITY;
        let (l, on) = vanilla(&id);
        let u = l.uniform(on, &id);
        let f = flags_cm(false);
        let white = [1.0; 4];
        let up = shade(&u, f, white, [0.0, 1.0, 0.0], [0.0; 4]);
        let down = shade(&u, f, white, [0.0, -1.0, 0.0], [0.0; 4]);
        // the ambient 0.4 alone below; both lights add 0.6 * cos on top: the up face is lit by (0.2, 1, -0.7) normalised, both ways
        assert!((down[0] - 0.4).abs() < 1e-6);
        let len = (0.04f32 + 1.0 + 0.49).sqrt();
        let want = 0.4 + 2.0 * 0.6 * (1.0 / len);
        assert!((up[0] - want.min(1.0)).abs() < 1e-5, "{up:?} vs {want}");
        assert_eq!(up[3], 1.0);
    }

    #[test]
    fn the_colour_multiplies_both_ambient_and_diffuse_and_the_alpha_is_the_diffuses() {
        let id = Mat4::IDENTITY;
        let (l, on) = vanilla(&id);
        let u = l.uniform(on, &id);
        let c = shade(&u, flags_cm(false), [0.5, 0.25, 1.0, 0.3], [0.0, -1.0, 0.0], [0.0; 4]);
        close(c, [0.2, 0.1, 0.4, 0.3]);
        // without colour material the material's own values are used (0.2 ambient, 0.8 diffuse)
        let plain = light_flags(true, l.tracks(), false, false, false);
        let c = shade(&u, plain, [0.5, 0.25, 1.0, 0.3], [0.0, -1.0, 0.0], [0.0; 4]);
        close(c, [0.08, 0.08, 0.08, 1.0]);
    }

    #[test]
    fn normalize_and_rescale_decide_how_a_scaled_normal_is_lit() {
        let mv = Mat4::scale(2.0, 2.0, 2.0);
        let l = Lighting {
            model_ambient: [0.0, 0.0, 0.0, 1.0],
            lights: {
                let mut a = Lighting::default().lights;
                a[0].position = [0.0, 1.0, 0.0, 0.0];
                a
            },
            ..Lighting::default()
        };
        let u = l.uniform(0b1, &mv);
        let lit = |normalize, rescale| shade(&u, light_flags(true, l.tracks(), true, normalize, rescale), [1.0; 4], [0.0, 1.0, 0.0], [0.0; 4])[0];
        // neither: the normal arrives at half length, so the face is half as bright; either option restores it
        assert!((lit(false, false) - 0.5).abs() < 1e-5);
        assert!((lit(true, false) - 1.0).abs() < 1e-5);
        assert!((lit(false, true) - 1.0).abs() < 1e-5);
        // normalize wins when both are on, and a zero normal stays dark
        assert!((lit(true, true) - 1.0).abs() < 1e-5);
        let dark = shade(&u, light_flags(true, l.tracks(), true, true, false), [1.0; 4], [0.0; 3], [0.0; 4])[0];
        assert_eq!(dark, 0.0);
    }

    #[test]
    fn only_the_lights_that_are_on_add_their_ambient_and_diffuse() {
        let id = Mat4::IDENTITY;
        let mut l = Lighting::default();
        l.lights[0].ambient = [0.1, 0.1, 0.1, 1.0];
        l.lights[1].ambient = [0.3, 0.3, 0.3, 1.0];
        l.lights[5].ambient = [0.5, 0.5, 0.5, 1.0];
        let u = l.uniform(0b100001, &id);
        assert!((u.lit_amb[0] - (0.2 + 0.1 + 0.5)).abs() < 1e-6);
        assert_eq!(u.lights[1][1], [0.0; 4], "light 1 is off: no diffuse");
        assert_eq!(u.lights[0][1], [1.0; 4]);
        let off = l.uniform(0, &id);
        assert_eq!(off.lights, [[[0.0; 4]; 2]; SHADER_LIGHTS]);
    }

    #[test]
    fn a_positional_light_points_from_the_vertex_to_the_light() {
        let id = Mat4::IDENTITY;
        let mut l = Lighting { model_ambient: [0.0, 0.0, 0.0, 1.0], ..Lighting::default() };
        assert!(l.set_light(g::LIGHT0, g::POSITION, [0.0, 10.0, 0.0, 1.0], &id));
        let u = l.uniform(1, &id);
        let f = light_flags(true, l.tracks(), true, true, false);
        // a vertex at the origin faces the light above it, one far above (y = 20) has the light below it
        assert!((shade(&u, f, [1.0; 4], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0])[0] - 1.0).abs() < 1e-6);
        assert_eq!(shade(&u, f, [1.0; 4], [0.0, 1.0, 0.0], [0.0, 20.0, 0.0, 1.0])[0], 0.0);
    }

    #[test]
    fn the_lighting_flags_pack_only_when_lighting_is_on() {
        let l = Lighting::default();
        assert_eq!(light_flags(false, l.tracks(), true, true, true), 0);
        let f = light_flags(true, l.tracks(), true, false, true);
        assert_eq!(f, FLAG_LIGHTING | FLAG_CM_AMBIENT | FLAG_CM_DIFFUSE | FLAG_RESCALE);
        let f = light_flags(true, l.tracks(), false, true, true);
        assert_eq!(f, FLAG_LIGHTING | FLAG_NORMALIZE);
        let e = Lighting { cm_mode: g::EMISSION, ..Lighting::default() };
        assert_eq!(light_flags(true, e.tracks(), true, false, false), FLAG_LIGHTING | FLAG_CM_EMISSION);
    }

    #[test]
    fn texgen_modes_and_planes() {
        let mut t = TexGen::default();
        assert!(t.set_mode(g::S, g::OBJECT_LINEAR));
        assert!(t.set_mode(g::Q, g::EYE_LINEAR));
        assert!(!t.set_mode(g::S, g::SPHERE_MAP));
        assert!(!t.set_mode(0x1234, g::EYE_LINEAR));
        assert_eq!(t.mode, [g::OBJECT_LINEAR, g::EYE_LINEAR, g::EYE_LINEAR, g::EYE_LINEAR]);
        assert!(t.set_plane(g::T, g::OBJECT_PLANE, [0.0, 0.0, 1.0, 0.0], &Mat4::translate(5.0, 0.0, 0.0)));
        assert_eq!(t.object_plane[1], [0.0, 0.0, 1.0, 0.0], "an object plane is stored as given");
        assert!(!t.set_plane(g::T, 0x1234, [0.0; 4], &Mat4::IDENTITY));
    }

    #[test]
    fn an_eye_plane_is_stored_through_the_inverse_modelview() {
        // the modelview moves the world up by 3: the plane y = 0 given then is the plane y = -3 in eye space... a point at eye y
        // has world y' = y - 3, so dot(p', eye) must equal dot(p, world)
        let mv = Mat4::translate(0.0, 3.0, 0.0);
        let mut t = TexGen::default();
        assert!(t.set_plane(g::Q, g::EYE_PLANE, [0.0, 1.0, 0.0, 0.0], &mv));
        let world = [1.0, 7.0, 2.0, 1.0];
        let eye = mv.transform(world);
        let p = t.eye_plane[3];
        let got: f32 = (0..4).map(|k| p[k] * eye[k]).sum();
        assert!((got - 7.0).abs() < 1e-5, "{got}");
    }

    #[test]
    fn texgen_flags_say_which_coordinates_and_which_space() {
        let mut t = TexGen::default();
        t.set_mode(g::S, g::OBJECT_LINEAR);
        let f = t.flags([true, true, false, true]);
        assert_eq!(f & FLAG_TEXGEN_S, FLAG_TEXGEN_S);
        assert_ne!(f & (FLAG_TEXGEN_S << 1), 0);
        assert_eq!(f & (FLAG_TEXGEN_S << 2), 0);
        assert_ne!(f & (FLAG_TEXGEN_S << 3), 0);
        // S is object-linear: not eye; T and Q are eye
        assert_eq!(f & FLAG_TEXGEN_EYE_S, 0);
        assert_ne!(f & (FLAG_TEXGEN_EYE_S << 1), 0);
        assert_ne!(f & (FLAG_TEXGEN_EYE_S << 3), 0);
        assert_eq!(t.flags([false; 4]), 0);
    }
}
