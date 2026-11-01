//! The pure maths of the studio's 3D view (ST-VK): the camera's OpenGL clip space to Vulkan's, the frustum planes the GPU culling tests, the far field's
//! clipmap tiling and the back-to-front sort of the see-through quads. Everything here is plain CPU code with tests.

/// A column-major 4x4 matrix (the studio camera's `Mat4`).
pub type Mat4 = [f32; 16];

/// The OpenGL-convention view-projection (clip `z` in `-w..w`, `y` up) as Vulkan's clip space (`z` in `0..w`, `y` down): `F * m` with
/// `F = [1 0 0 0; 0 -1 0 0; 0 0 .5 .5; 0 0 0 1]`.
pub fn gl_to_vk(m: &Mat4) -> Mat4 {
    let mut o = *m;
    for c in 0..4 {
        o[c * 4 + 1] = -m[c * 4 + 1];
        o[c * 4 + 2] = 0.5 * m[c * 4 + 2] + 0.5 * m[c * 4 + 3];
    }
    o
}

/// `m * p` for a point (w = 1): clip x, y, z, w.
pub fn transform(m: &Mat4, p: [f32; 3]) -> [f32; 4] {
    let mut o = [0.0; 4];
    for (r, v) in o.iter_mut().enumerate() {
        *v = m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r];
    }
    o
}

/// The inverse of an affine-projective matrix by cofactors (the camera's matrix is invertible; a singular one gives the identity).
pub fn invert(m: &Mat4) -> Mat4 {
    let a = |r: usize, c: usize| m[c * 4 + r] as f64;
    // 2x2 sub-determinants of the top and bottom halves (the classic scheme)
    let s0 = a(0, 0) * a(1, 1) - a(1, 0) * a(0, 1);
    let s1 = a(0, 0) * a(1, 2) - a(1, 0) * a(0, 2);
    let s2 = a(0, 0) * a(1, 3) - a(1, 0) * a(0, 3);
    let s3 = a(0, 1) * a(1, 2) - a(1, 1) * a(0, 2);
    let s4 = a(0, 1) * a(1, 3) - a(1, 1) * a(0, 3);
    let s5 = a(0, 2) * a(1, 3) - a(1, 2) * a(0, 3);
    let c5 = a(2, 2) * a(3, 3) - a(3, 2) * a(2, 3);
    let c4 = a(2, 1) * a(3, 3) - a(3, 1) * a(2, 3);
    let c3 = a(2, 1) * a(3, 2) - a(3, 1) * a(2, 2);
    let c2 = a(2, 0) * a(3, 3) - a(3, 0) * a(2, 3);
    let c1 = a(2, 0) * a(3, 2) - a(3, 0) * a(2, 2);
    let c0 = a(2, 0) * a(3, 1) - a(3, 0) * a(2, 1);
    let det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
    if det.abs() < 1e-30 {
        return [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    }
    let id = 1.0 / det;
    let mut r = [[0f64; 4]; 4];
    r[0][0] = (a(1, 1) * c5 - a(1, 2) * c4 + a(1, 3) * c3) * id;
    r[0][1] = (-a(0, 1) * c5 + a(0, 2) * c4 - a(0, 3) * c3) * id;
    r[0][2] = (a(3, 1) * s5 - a(3, 2) * s4 + a(3, 3) * s3) * id;
    r[0][3] = (-a(2, 1) * s5 + a(2, 2) * s4 - a(2, 3) * s3) * id;
    r[1][0] = (-a(1, 0) * c5 + a(1, 2) * c2 - a(1, 3) * c1) * id;
    r[1][1] = (a(0, 0) * c5 - a(0, 2) * c2 + a(0, 3) * c1) * id;
    r[1][2] = (-a(3, 0) * s5 + a(3, 2) * s2 - a(3, 3) * s1) * id;
    r[1][3] = (a(2, 0) * s5 - a(2, 2) * s2 + a(2, 3) * s1) * id;
    r[2][0] = (a(1, 0) * c4 - a(1, 1) * c2 + a(1, 3) * c0) * id;
    r[2][1] = (-a(0, 0) * c4 + a(0, 1) * c2 - a(0, 3) * c0) * id;
    r[2][2] = (a(3, 0) * s4 - a(3, 1) * s2 + a(3, 3) * s0) * id;
    r[2][3] = (-a(2, 0) * s4 + a(2, 1) * s2 - a(2, 3) * s0) * id;
    r[3][0] = (-a(1, 0) * c3 + a(1, 1) * c1 - a(1, 2) * c0) * id;
    r[3][1] = (a(0, 0) * c3 - a(0, 1) * c1 + a(0, 2) * c0) * id;
    r[3][2] = (-a(3, 0) * s3 + a(3, 1) * s1 - a(3, 2) * s0) * id;
    r[3][3] = (a(2, 0) * s3 - a(2, 1) * s1 + a(2, 2) * s0) * id;
    let mut o = [0f32; 16];
    for (row, vals) in r.iter().enumerate() {
        for (col, v) in vals.iter().enumerate() {
            o[col * 4 + row] = *v as f32;
        }
    }
    o
}

/// The six inward planes `(nx, ny, nz, d)` of a Vulkan-clip view-projection (a point is inside when `n . p + d >= 0` for all six): left, right, top,
/// bottom, near (`z >= 0`), far (`z <= w`). Not normalised.
pub fn frustum_planes(vk: &Mat4) -> [[f32; 4]; 6] {
    let row = |r: usize| [vk[r], vk[4 + r], vk[8 + r], vk[12 + r]];
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    [add(r3, r0), sub(r3, r0), add(r3, r1), sub(r3, r1), r2, sub(r3, r2)]
}

/// Whether the box is entirely outside one of the planes (the test the culling shader makes).
pub fn aabb_outside(planes: &[[f32; 4]; 6], min: [f32; 3], max: [f32; 3]) -> bool {
    planes.iter().any(|p| {
        let c = [if p[0] > 0.0 { max[0] } else { min[0] }, if p[1] > 0.0 { max[1] } else { min[1] }, if p[2] > 0.0 { max[2] } else { min[2] }];
        p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3] < 0.0
    })
}

// ------------------------------------------------------------------ the far field's clipmap

/// Texels per side of a clipmap level.
pub const CLIP_SIZE: u32 = 128;
/// The most levels.
pub const CLIP_LEVELS: usize = 4;

/// One level of the clipmap: a `size x size` grid of samples `spacing` blocks apart whose texel (0, 0) is at world block `origin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipLevel {
    pub level: u32,
    pub spacing: u32,
    pub size: u32,
    pub origin: [i32; 2],
}

impl ClipLevel {
    /// The world rectangle the samples span `[x0, z0, x1, z1]` (the last texel's position is the edge).
    pub fn rect(&self) -> [i32; 4] {
        let span = (self.size as i32 - 1) * self.spacing as i32;
        [self.origin[0], self.origin[1], self.origin[0] + span, self.origin[1] + span]
    }

    /// The world block of texel `(tx, tz)`.
    pub fn texel_pos(&self, tx: u32, tz: u32) -> [i32; 2] {
        [self.origin[0] + (tx * self.spacing) as i32, self.origin[1] + (tz * self.spacing) as i32]
    }
}

/// The origin of a level of the given spacing centred on `cam`: snapped to 8 texels of the level, so a moving camera re-fills a level only when it
/// has moved that far, and the grids of all levels line up (every origin is a multiple of its own spacing, and of the finer ones').
pub fn snap_origin(cam: f32, spacing: u32, size: u32) -> i32 {
    let step = (spacing * 8) as f32;
    ((cam - (size * spacing) as f32 * 0.5) / step).floor() as i32 * step as i32
}

/// The levels around `(cam_x, cam_z)`: level `i` has spacing `base << i`.
pub fn clip_levels(cam_x: f32, cam_z: f32, base: u32, size: u32, count: usize) -> Vec<ClipLevel> {
    (0..count.min(CLIP_LEVELS))
        .map(|i| {
            let spacing = base.max(1) << i;
            ClipLevel { level: i as u32, spacing, size, origin: [snap_origin(cam_x, spacing, size), snap_origin(cam_z, spacing, size)] }
        })
        .collect()
}

/// The rectangle each level leaves to finer data `[x0, z0, x1, z1]` (world blocks): level 0 leaves the near terrain (`near`, or nothing), level `i` the
/// area of level `i - 1` shrunk by `margin` texels of that level on every side (the margin makes the levels overlap a little, so no crack opens when
/// the finer one is still being filled at its edge).
pub fn holes(levels: &[ClipLevel], near: Option<[i32; 4]>, margin: u32) -> Vec<[i32; 4]> {
    let mut out = Vec::with_capacity(levels.len());
    for (i, _) in levels.iter().enumerate() {
        if i == 0 {
            out.push(near.unwrap_or([0, 0, 0, 0]));
        } else {
            let f = &levels[i - 1];
            let r = f.rect();
            let m = (margin * f.spacing) as i32;
            out.push([r[0] + m, r[1] + m, r[2] - m, r[3] - m]);
        }
    }
    out
}

/// The sample positions of the texels of `level` that no finer level covers, as a count (what is worth generating for the level).
pub fn uncovered_texels(level: &ClipLevel, hole: [i32; 4]) -> usize {
    let mut n = 0;
    for tz in 0..level.size {
        for tx in 0..level.size {
            let p = level.texel_pos(tx, tz);
            if !(p[0] >= hole[0] && p[0] < hole[2] && p[1] >= hole[1] && p[1] < hole[3]) {
                n += 1;
            }
        }
    }
    n
}

// ------------------------------------------------------------------ see-through quads

/// Sorts the quads (6 vertices each, packed as the mesher writes them: sixteenths of a block from the chunk's corner in the first 6 bytes) far to near for
/// an eye at `eye16` (the same unit).
pub fn sort_quads_back_to_front(v: &mut Vec<[u32; 4]>, eye16: [f32; 3]) {
    let n = v.len() / 6;
    if n < 2 {
        return;
    }
    let pos = |w: &[u32; 4]| [(w[0] & 0xffff) as f32, (w[0] >> 16) as f32, (w[1] & 0xffff) as f32];
    let mut keys: Vec<(f32, usize)> = (0..n)
        .map(|q| {
            let mut c = [0f32; 3];
            for vert in &v[q * 6..q * 6 + 6] {
                let p = pos(vert);
                for a in 0..3 {
                    c[a] += p[a] / 6.0;
                }
            }
            let d = [c[0] - eye16[0], c[1] - eye16[1], c[2] - eye16[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2], q)
        })
        .collect();
    keys.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = Vec::with_capacity(v.len());
    for (_, q) in keys {
        out.extend_from_slice(&v[q * 6..q * 6 + 6]);
    }
    *v = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let t = 1.0 / (fovy / 2.0).tan();
        let mut m = [0.0; 16];
        m[0] = t / aspect;
        m[5] = t;
        m[10] = (far + near) / (near - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * near / (near - far);
        m
    }

    #[test]
    fn the_vulkan_clip_space_puts_the_near_plane_at_zero_and_flips_y() {
        let gl = perspective(1.0, 1.5, 0.5, 200.0);
        let vk = gl_to_vk(&gl);
        // a point on the near plane straight ahead, and one on the far plane
        let n = transform(&vk, [0.0, 0.0, -0.5]);
        assert!((n[2] / n[3]).abs() < 1e-5, "near maps to z 0: {n:?}");
        let f = transform(&vk, [0.0, 0.0, -200.0]);
        assert!((f[2] / f[3] - 1.0).abs() < 1e-4, "far maps to z 1: {f:?}");
        // a point above the axis is at the top in GL (y > 0) and at y < 0 in Vulkan
        let up_gl = transform(&gl, [0.0, 1.0, -5.0]);
        let up_vk = transform(&vk, [0.0, 1.0, -5.0]);
        assert!(up_gl[1] > 0.0 && up_vk[1] < 0.0);
        assert_eq!(up_gl[0], up_vk[0]);
        assert_eq!(up_gl[3], up_vk[3]);
    }

    #[test]
    fn the_inverse_undoes_the_matrix() {
        let m = gl_to_vk(&perspective(1.0, 1.5, 0.5, 200.0));
        let inv = invert(&m);
        for p in [[0.0, 0.0, -3.0], [4.0, -2.0, -50.0], [-9.0, 7.0, -120.0]] {
            let c = transform(&m, p);
            let ndc = [c[0] / c[3], c[1] / c[3], c[2] / c[3]];
            let back = transform(&inv, ndc);
            let b = [back[0] / back[3], back[1] / back[3], back[2] / back[3]];
            for a in 0..3 {
                assert!((b[a] - p[a]).abs() < 1e-2 * p[a].abs().max(1.0), "{p:?} -> {b:?}");
            }
        }
    }

    #[test]
    fn the_frustum_planes_keep_what_is_in_view_and_cull_the_rest() {
        let vk = gl_to_vk(&perspective(1.0, 1.0, 0.5, 100.0));
        let planes = frustum_planes(&vk);
        // a box straight ahead is inside; behind the eye, to the side, beyond the far plane: outside
        assert!(!aabb_outside(&planes, [-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]));
        assert!(aabb_outside(&planes, [-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]));
        assert!(aabb_outside(&planes, [500.0, -1.0, -11.0], [502.0, 1.0, -9.0]));
        assert!(aabb_outside(&planes, [-1.0, -1.0, -300.0], [1.0, 1.0, -250.0]));
        // a box that straddles the edge is kept
        assert!(!aabb_outside(&planes, [4.0, -1.0, -11.0], [40.0, 1.0, -9.0]));
    }

    #[test]
    fn the_gpu_and_the_cpu_cull_the_same_chunks() {
        // the studio's own camera frustum against a grid of chunk boxes: the planes agree with a clip-space test of the eight corners
        let vk = gl_to_vk(&perspective(1.0, 1.6, 0.3, 400.0));
        let planes = frustum_planes(&vk);
        let mut kept = 0;
        for gx in -20..20 {
            for gz in -40..0 {
                let (min, max) = ([gx as f32 * 16.0, 0.0, gz as f32 * 16.0], [gx as f32 * 16.0 + 16.0, 60.0, gz as f32 * 16.0 + 16.0]);
                let by_planes = !aabb_outside(&planes, min, max);
                let mut out = [true; 6];
                for i in 0..8 {
                    let p = [if i & 1 == 0 { min[0] } else { max[0] }, if i & 2 == 0 { min[1] } else { max[1] }, if i & 4 == 0 { min[2] } else { max[2] }];
                    let c = transform(&vk, p);
                    out[0] &= c[0] < -c[3];
                    out[1] &= c[0] > c[3];
                    out[2] &= c[1] < -c[3];
                    out[3] &= c[1] > c[3];
                    out[4] &= c[2] < 0.0;
                    out[5] &= c[2] > c[3];
                }
                let by_corners = !out.iter().any(|&o| o);
                // (the plane test may keep a box the corner test rejects: it is conservative, never the other way round)
                if by_corners {
                    assert!(by_planes);
                }
                kept += by_planes as usize;
            }
        }
        assert!(kept > 10 && kept < 1600);
    }

    #[test]
    fn clipmap_levels_line_up_and_follow_the_camera_in_steps() {
        let a = clip_levels(1000.0, -500.0, 8, CLIP_SIZE, 3);
        assert_eq!(a.iter().map(|l| l.spacing).collect::<Vec<_>>(), vec![8, 16, 32]);
        for l in &a {
            // every origin is a multiple of its own spacing and of the finest one
            assert_eq!(l.origin[0] % l.spacing as i32, 0);
            assert_eq!(l.origin[1] % l.spacing as i32, 0);
            assert_eq!(l.origin[0] % 8, 0);
            // the camera is inside its level
            let r = l.rect();
            assert!(r[0] as f32 <= 1000.0 && 1000.0 <= r[2] as f32 && r[1] as f32 <= -500.0 && -500.0 <= r[3] as f32);
        }
        // a small move leaves the origins alone, a big one moves the finest first
        let b = clip_levels(1010.0, -500.0, 8, CLIP_SIZE, 3);
        assert_eq!(a, b);
        let c = clip_levels(1200.0, -500.0, 8, CLIP_SIZE, 3);
        assert_ne!(a[0].origin, c[0].origin);
        // the coarsest level reaches 4 km across at spacing 32
        assert_eq!(a[2].rect()[2] - a[2].rect()[0], 127 * 32);
    }

    #[test]
    fn each_level_leaves_the_finer_area_to_the_finer_level() {
        let lv = clip_levels(0.0, 0.0, 8, CLIP_SIZE, 3);
        let near = [-192, -192, 192, 192];
        let h = holes(&lv, Some(near), 2);
        assert_eq!(h[0], near);
        let r0 = lv[0].rect();
        assert_eq!(h[1], [r0[0] + 16, r0[1] + 16, r0[2] - 16, r0[3] - 16]);
        // the finest level draws the ring between the near terrain and its own edge; the coarse ones only their outer rings
        let u0 = uncovered_texels(&lv[0], h[0]);
        let u1 = uncovered_texels(&lv[1], h[1]);
        assert!(u0 > 0 && u0 < (CLIP_SIZE * CLIP_SIZE) as usize);
        assert!(u1 > 0 && u1 < (CLIP_SIZE * CLIP_SIZE) as usize);
        // no near terrain: level 0 has an empty hole (it draws everything)
        assert_eq!(uncovered_texels(&lv[0], holes(&lv, None, 2)[0]), (CLIP_SIZE * CLIP_SIZE) as usize);
    }

    fn quad(z: u32) -> [[u32; 4]; 6] {
        let mut v = [[0u32; 4]; 6];
        for (i, w) in v.iter_mut().enumerate() {
            w[0] = i as u32 % 2;
            w[1] = z;
            w[2] = i as u32;
        }
        v
    }

    #[test]
    fn the_see_through_quads_are_sorted_far_to_near() {
        let mut v: Vec<[u32; 4]> = Vec::new();
        for z in [10u32, 40, 20, 30] {
            v.extend_from_slice(&quad(z));
        }
        sort_quads_back_to_front(&mut v, [0.0, 0.0, 0.0]);
        let zs: Vec<u32> = v.chunks(6).map(|q| q[0][1] & 0xffff).collect();
        assert_eq!(zs, vec![40, 30, 20, 10]);
        sort_quads_back_to_front(&mut v, [0.0, 0.0, 100.0]);
        let zs: Vec<u32> = v.chunks(6).map(|q| q[0][1] & 0xffff).collect();
        assert_eq!(zs, vec![10, 20, 30, 40]);
        // one quad, none: nothing to do
        let mut one: Vec<[u32; 4]> = quad(5).to_vec();
        sort_quads_back_to_front(&mut one, [1.0, 2.0, 3.0]);
        assert_eq!(one.len(), 6);
        let mut none: Vec<[u32; 4]> = Vec::new();
        sort_quads_back_to_front(&mut none, [0.0; 3]);
        assert!(none.is_empty());
    }
}
