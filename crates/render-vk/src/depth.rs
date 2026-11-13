//! The reverse-Z depth of a far projection (render distance over 32 chunks, or the LOD range).
//!
//! Every Vulkan pass already clears depth to 0, tests `GREATER(_OR_EQUAL)` and writes `(w - z) / 2` (near 1, far 0) in a D32_SFLOAT target. Reverse-Z
//! puts the float's fine steps at the far end, but the vertex shaders took `(w - z) / 2` of the clip position: `w` and `z` are both about the distance
//! there, and their difference (the depth, 0.025 at 1280 blocks for a far plane at 2560) was lost in the f32 rounding of `z`: a step of 6e-5, or about 3
//! blocks of distance at 1280 (the depth falls by only 2e-5 per block). Near and far surfaces then z-fought.
//!
//! With the far plane over [`HP_FAR`] the shaders (`shaders/parts/depth.wgsl`, put in front of the emulator, terrain, LOD and particle shaders by
//! `build.rs`) take the difference on the matrix rows (`row 3 - row 2`, exact for a `gluPerspective` matrix) and then dot it with the eye position: no
//! cancellation, the error is that of one f32 sum of the result's own size. Up to [`HP_FAR`] (render distance 32 and below, 1024 blocks) the original
//! expression stays, so those pictures are bit for bit what they were. The gate reads the projection itself, so it needs no setting plumbing and
//! crossing 32 chunks (the slider, the LOD range, the clouds' far plane) applies on the next frame: there is no pipeline or clear value to rebuild.
//!
//! This module repeats the shader's gate and expression in Rust (the tests below pin the numbers, and that the WGSL text carries the same constant).

/// The far plane, in blocks, above which the depth row is taken on the matrix. Render distance 32 is 1024 (`2 * 32 * 16`); 1040 leaves the gate clear
/// of the 0.15 % that the f32 matrix entries put on `far = b / (a + 1)`, and render distance 33 (1056) is over it.
pub const HP_FAR: f32 = 1040.0;

/// Whether the column-major GL projection `p` is a `gluPerspective` one whose far plane is over [`HP_FAR`]. `far = p[14] / (p[10] + 1)` (both
/// negative, so the comparison flips); an orthographic matrix (`p[11] == 0`), the identity and any other shape are not.
pub fn high_precision(p: &[f32; 16]) -> bool {
    p[11] == -1.0 && p[15] == 0.0 && p[10] < -1.0 && p[14] < HP_FAR * (p[10] + 1.0)
}

/// `clip = p * eye` (column major), in f32 like the shader.
pub fn clip_of(p: &[f32; 16], eye: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|r| p[r] * eye[0] + p[4 + r] * eye[1] + p[8 + r] * eye[2] + p[12 + r] * eye[3])
}

/// The pass' reverse-Z depth `z'` of `eye` (`z' / w` is 1 at the near plane, 0 at the far plane): what `reverse_z_depth` in the shaders returns.
pub fn reverse_z_depth(p: &[f32; 16], eye: [f32; 4]) -> f32 {
    if high_precision(p) {
        let row: [f32; 4] = std::array::from_fn(|c| p[c * 4 + 3] - p[c * 4 + 2]);
        (row[0] * eye[0] + row[1] * eye[1] + row[2] * eye[2] + row[3] * eye[3]) * 0.5
    } else {
        let c = clip_of(p, eye);
        (c[3] - c[2]) * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `render_gl::glu_perspective`'s matrix, in the same f32 operations.
    fn perspective(fovy: f32, aspect: f32, z_near: f32, z_far: f32) -> [f32; 16] {
        let radians = fovy / 2.0 * std::f32::consts::PI / 180.0;
        let delta_z = z_far - z_near;
        let sine = (radians as f64).sin() as f32;
        let cotangent = (radians as f64).cos() as f32 / sine;
        let mut m = [0f32; 16];
        m[0] = cotangent / aspect;
        m[5] = cotangent;
        m[10] = -(z_far + z_near) / delta_z;
        m[11] = -1.0;
        m[14] = -2.0 * z_near * z_far / delta_z;
        m
    }

    /// The projection of a render distance: `far = 2 * RD * 16`, near 0.05 (`game.rs` setupCamera).
    fn for_render_distance(rd: u32) -> [f32; 16] {
        perspective(70.0, 16.0 / 9.0, 0.05, rd as f32 * 16.0 * 2.0)
    }

    /// An eye-space position straight ahead and off to the side.
    fn eye_at(d: f32, x: f32, y: f32) -> [f32; 4] {
        [x, y, -d, 1.0]
    }

    /// The old expression, as the shaders had it.
    fn old_depth(p: &[f32; 16], eye: [f32; 4]) -> f32 {
        let c = clip_of(p, eye);
        (c[3] - c[2]) * 0.5
    }

    #[test]
    fn up_to_render_distance_32_the_old_matrices_and_expression_are_used() {
        for rd in 2..=32 {
            let p = for_render_distance(rd);
            assert!(!high_precision(&p), "rd {rd}");
            for d in [0.06f32, 1.0, 17.3, 200.0, rd as f32 * 16.0] {
                let e = eye_at(d, 3.0, -2.0);
                assert_eq!(reverse_z_depth(&p, e).to_bits(), old_depth(&p, e).to_bits(), "rd {rd} d {d}");
            }
        }
    }

    #[test]
    fn over_render_distance_32_the_depth_row_is_taken_on_the_matrix() {
        for rd in 33..=80 {
            assert!(high_precision(&for_render_distance(rd)), "rd {rd}");
        }
        // the LOD range, or the clouds' far plane, over 1040 at a small render distance
        assert!(high_precision(&perspective(70.0, 16.0 / 9.0, 0.05, 1500.0)));
        assert!(!high_precision(&perspective(70.0, 16.0 / 9.0, 0.05, 1040.0)));
        assert!(!high_precision(&perspective(70.0, 16.0 / 9.0, 0.05, 700.0)));
    }

    #[test]
    fn other_projections_never_take_the_new_path() {
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        assert!(!high_precision(&identity));
        // glOrtho(0, 320, 240, 0, 1000, 3000): the GUI
        let ortho = [2.0 / 320.0, 0.0, 0.0, 0.0, 0.0, -2.0 / 240.0, 0.0, 0.0, 0.0, 0.0, -2.0 / 2000.0, 0.0, -1.0, 1.0, -2.0, 1.0];
        assert!(!high_precision(&ortho));
        assert!(!high_precision(&[0.0; 16]));
    }

    #[test]
    fn the_jitter_of_the_projection_does_not_change_the_gate_or_the_depth() {
        // TAAU: `T * P` changes the x and y rows only (x' = x + j * w)
        let p = for_render_distance(64);
        let mut j = p;
        for c in 0..4 {
            j[c * 4] += 0.001 * p[c * 4 + 3];
            j[c * 4 + 1] -= 0.002 * p[c * 4 + 3];
        }
        assert!(high_precision(&j));
        let e = eye_at(900.0, 100.0, 5.0);
        assert_eq!(reverse_z_depth(&p, e), reverse_z_depth(&j, e));
    }

    /// The depth of the f32 matrix at `eye`, exact: `z' = (w - z) / 2` summed in f64.
    fn exact(p: &[f32; 16], eye: [f32; 4]) -> f64 {
        (0..4).map(|c| (p[c * 4 + 3] as f64 - p[c * 4 + 2] as f64) * eye[c] as f64).sum::<f64>() * 0.5
    }

    #[test]
    fn at_render_distance_80_the_depth_has_no_rounding_noise_where_the_old_one_had_blocks_of_it() {
        let p = for_render_distance(80);
        let (mut worst_new, mut worst_old) = (0f64, 0f64);
        let mut last = f32::MAX;
        // every half block from 900 to 2500, on the axis: strictly falling (a nearer surface is always larger)
        let mut d = 900.0f32;
        while d < 2500.0 {
            let e = eye_at(d, 0.0, 0.0);
            let new = reverse_z_depth(&p, e);
            assert!(new < last, "d {d}: {new} !< {last}");
            last = new;
            d += 0.5;
        }
        // off-axis points, where all four terms of the sum are large
        for i in 0..4000 {
            let d = 700.0 + i as f32 * 0.43;
            let e = eye_at(d, (i % 37) as f32 * 19.0 - 340.0, (i % 11) as f32 * 41.0 - 200.0);
            let ex = exact(&p, e);
            worst_new = worst_new.max((reverse_z_depth(&p, e) as f64 - ex).abs());
            worst_old = worst_old.max((old_depth(&p, e) as f64 - ex).abs());
        }
        // the depth falls by 2e-5 per block at this far plane: the new error is a few hundredths of a block, the old one several blocks
        let per_block = 0.05 / (2560.0 - 0.05);
        assert!(worst_new < 0.05 * per_block, "new error {worst_new} ({} blocks)", worst_new / per_block);
        assert!(worst_old > 1.0 * per_block, "old error {worst_old} ({} blocks)", worst_old / per_block);
    }

    #[test]
    fn the_near_plane_is_one_and_the_far_plane_zero() {
        let p = for_render_distance(80);
        let w = |d: f32| clip_of(&p, eye_at(d, 0.0, 0.0))[3];
        for (d, want) in [(0.05f32, 1.0f64), (2560.0, 0.0)] {
            let got = reverse_z_depth(&p, eye_at(d, 0.0, 0.0)) as f64 / w(d) as f64;
            assert!((got - want).abs() < 2e-3, "d {d}: {got}");
        }
    }

    #[test]
    fn the_shaders_carry_this_gate() {
        let text = include_str!("../shaders/parts/depth.wgsl");
        assert!(text.contains(&format!("const HP_FAR: f32 = {HP_FAR:?};")));
        assert!(text.contains("p[2][3] == -1.0 && p[3][3] == 0.0 && p[2][2] < -1.0 && p[3][2] < HP_FAR * (p[2][2] + 1.0)"));
        assert!(text.contains("return (clip.w - clip.z) * 0.5;"));
        // every shader that writes a clip position calls it (and none keeps the old inline expression)
        for (name, src) in [
            ("emu", include_str!("../shaders/emu.wgsl")),
            ("terrain", include_str!("../shaders/terrain.wgsl")),
            ("lod", include_str!("../shaders/lod.wgsl")),
            ("particle", include_str!("../shaders/particle.wgsl")),
        ] {
            assert!(src.contains("reverse_z_depth("), "{name}");
            assert!(!src.contains("(clip.w - clip.z) * 0.5") && !src.contains("(cl.w - cl.z) * 0.5") && !src.contains("(c.w - c.z) * 0.5"), "{name}");
        }
    }
}
