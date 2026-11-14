//! LK-3: the CPU mirrors of the foliage maths of `shaders/lod.wgsl` (docs/extensions/lod/LOOK-IMPL.md, "LK-3 Foliage"), unit-tested: the cell hash, the hashed-alpha
//! threshold (Wyman and McGuire's remap of the lerp of two hash levels), and the layers of leaves a face stands for. Every constant is also checked against the
//! shader's source text.

/// The shade of the leaves seen through a hole of a point-sampled leaf face.
pub const BEHIND_SHADE: f32 = 0.8;
/// The most layers of foliage a face counts.
pub const LAYERS_MAX: f32 = 8.0;

/// "lowbias32" (public domain), the shader's `lowbias32`.
pub fn lowbias32(v: u32) -> u32 {
    let mut x = v;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// The shader's `hash4`.
pub fn hash4(c: [i32; 3], s: u32) -> u32 {
    lowbias32(c[0] as u32 ^ lowbias32(c[1] as u32 ^ lowbias32(c[2] as u32 ^ lowbias32(s))))
}

/// The shader's `u01`: 24 bits of the hash as a float in `[0, 1)`.
pub fn u01(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// The remap of `x`, the lerp of two uniforms with weight `t` on the second: uniform again (Wyman and McGuire 2017).
pub fn wyman_remap(x: f32, t: f32) -> f32 {
    let s = t.min(1.0 - t).max(1e-4);
    let r = if x < s {
        x * x / (2.0 * s * (1.0 - s))
    } else if x > 1.0 - s {
        1.0 - (1.0 - x) * (1.0 - x) / (2.0 * s * (1.0 - s))
    } else {
        (x - 0.5 * s) / (1.0 - s)
    };
    r.clamp(1e-6, 1.0)
}

/// The shader's `hashed_threshold`: `tp` the world texel position (blocks along the face's axes times the tile's edge), `plane` the face's block along its
/// normal, `lod` the mip level the sample was taken at (fractional).
pub fn hashed_threshold(plane: i32, face: u32, tp: [f32; 2], lod: f32) -> f32 {
    let l = lod.clamp(0.0, 20.0);
    let l0 = l.floor();
    let t = l - l0;
    let sh = l0 as u32;
    let i0 = [tp[0].floor() as i32, tp[1].floor() as i32];
    let cell = |sh: u32| u01(hash4([i0[0] >> sh, i0[1] >> sh, plane], face | 0x100 | (sh << 12)));
    let (a, b) = (cell(sh), cell(sh + 1));
    wyman_remap(a + (b - a) * t, t)
}

/// The layers of leaves a face stands for: `depth` voxels (1..=4) of `scale` blocks each (2^level) behind it, thinned by the voxel's fill code
/// (`mc_lod::mip::leaf_fill_code`; read only at levels >= 1), plus the face itself. A single leaf block (depth 1, level 0) is 2: its front and its back
/// seen through the holes, as vanilla's fancy leaves draw all their faces.
pub fn leaf_layers(depth: u32, scale: f32, fill_code: u32, k: f32) -> f32 {
    let fill = if scale > 1.5 { 1.0 - fill_code as f32 * 0.25 } else { 1.0 };
    (1.0 + k * depth as f32 * scale * fill).min(LAYERS_MAX)
}

/// The chance that the layers behind a hole of a point-sampled leaf face cover its texel (tile coverage `cov`): `1 - (1 - cov)^(layers - 1)`.
pub fn behind_chance(cov: f32, layers: f32) -> f32 {
    if layers <= 1.0 {
        0.0
    } else {
        1.0 - (1.0 - cov).powf(layers - 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shader() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/lod.wgsl")).unwrap().replace("\r\n", "\n")
    }

    #[test]
    fn the_constants_are_the_shaders() {
        let s = shader();
        assert!(s.contains(&format!("const LEAF_BEHIND_SHADE: f32 = {BEHIND_SHADE:?};")));
        assert!(s.contains(&format!("const LEAF_LAYERS_MAX: f32 = {LAYERS_MAX:?};")));
        // the hash is the same lowbias32
        assert!(s.contains("x = x * 0x7feb352du;") && s.contains("x = x * 0x846ca68bu;"));
        // the salts of the foliage hashes and the remap
        assert!(s.contains("face | 0x100u | (sh << 12u)") && s.contains("in.face | 0x200u"));
        assert!(s.contains("x * x / (2.0 * s * (1.0 - s))") && s.contains("(x - 0.5 * s) / (1.0 - s)"));
    }

    #[test]
    fn the_hash_is_pinned() {
        // (values computed from the published algorithm; negative block coordinates are the two's complement bits, as the shader's bitcast)
        assert_eq!(lowbias32(0), 0);
        assert_eq!((lowbias32(1), lowbias32(0x1234_5678)), (0x6889_90c0, 0xf5e7_1c96));
        assert_eq!((hash4([1, 2, 3], 0), hash4([-5, 7, 9], 0x101)), (0xacfd_7e59, 0x08e1_ff0e));
        assert!(u01(u32::MAX) < 1.0 && u01(0) == 0.0);
        assert_ne!(hash4([1, 2, 3], 0), hash4([3, 2, 1], 0));
    }

    /// The largest distance between the empirical CDF of `n` thresholds and the uniform one.
    fn ks(lod: f32, n: u32) -> f64 {
        let mut v: Vec<f32> = (0..n)
            .map(|i| {
                // positions: a scattered walk over a large area of world texels
                let h = lowbias32(i ^ 0x9e37_79b9);
                let x = (h & 0x3ff) as f32 + u01(lowbias32(h)) ;
                let y = ((h >> 10) & 0x3ff) as f32 + u01(lowbias32(h ^ 0x55));
                hashed_threshold((h >> 20) as i32 & 63, i & 7, [x, y], lod)
            })
            .collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v.iter().enumerate().map(|(i, &x)| ((i as f64 + 1.0) / n as f64 - x as f64).abs().max((i as f64 / n as f64 - x as f64).abs())).fold(0.0, f64::max)
    }

    #[test]
    fn the_remapped_threshold_is_uniform_at_every_blend() {
        // lod = level + t: t = 0, 0.3, 0.5 (and the mirror 0.7)
        for lod in [2.0f32, 2.3, 2.5, 2.7, 0.5, 5.0] {
            let d = ks(lod, 60_000);
            assert!(d < 0.02, "lod {lod}: the thresholds are off the uniform by {d}");
        }
        // an unblended threshold is the hash itself, 1e-6..1
        assert!((0.0..=1.0).contains(&hashed_threshold(3, 1, [10.5, 20.5], 0.0)));
        // the plain lerp WITHOUT the remap would not pass: it clusters round 0.5 (a sanity check of the test)
        let n = 60_000u32;
        let mut v: Vec<f32> = (0..n).map(|i| { let a = u01(lowbias32(i)); let b = u01(lowbias32(i ^ 0xabcd_1234)); (a + b) * 0.5 }).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let d = v.iter().enumerate().map(|(i, &x)| ((i as f64 + 0.5) / n as f64 - x as f64).abs()).fold(0.0, f64::max);
        assert!(d > 0.05, "the unremapped lerp is visibly non-uniform ({d})");
    }

    #[test]
    fn the_holes_sit_still_in_world_texels() {
        // the same world texel gives the same threshold whatever position inside it the sample has (the holes do not crawl with the camera)
        for lod in [0.0f32, 1.3, 3.7] {
            let a = hashed_threshold(4, 2, [100.1, 37.2], lod);
            let b = hashed_threshold(4, 2, [100.9, 37.8], lod);
            assert_eq!(a, b);
        }
        // and one level up the cells are twice as large
        assert_eq!(hashed_threshold(4, 2, [100.5, 37.5], 1.0), hashed_threshold(4, 2, [101.4, 36.6], 1.0));
    }

    #[test]
    fn the_layers_of_foliage_follow_depth_scale_and_fill() {
        // a single leaf block: front + back
        assert_eq!(leaf_layers(1, 1.0, 0, 1.0), 2.0);
        assert_eq!(leaf_layers(2, 1.0, 0, 0.5), 2.0);
        // a 3-deep canopy at level 0
        assert_eq!(leaf_layers(3, 1.0, 0, 1.0), 4.0);
        // level 1 voxels (2 blocks), a half full group (code 2): 1 + 2 * 2 * 0.5
        assert_eq!(leaf_layers(2, 2.0, 2, 1.0), 3.0);
        // the fill code is not read at level 0 (the decay flags live there)
        assert_eq!(leaf_layers(2, 1.0, 3, 1.0), 3.0);
        // capped
        assert_eq!(leaf_layers(4, 8.0, 0, 1.0), LAYERS_MAX);
        // the hole fill: nothing behind a single layer; with 2 layers and half coverage, half of the holes are filled
        assert_eq!(behind_chance(0.5, 1.0), 0.0);
        assert!((behind_chance(0.5, 2.0) - 0.5).abs() < 1e-6);
        assert!((behind_chance(0.7, 3.0) - (1.0 - 0.09)).abs() < 1e-6);
        assert_eq!(behind_chance(0.0, 5.0), 0.0);
    }

    #[test]
    fn the_background_fraction_of_a_leaf_wall_is_the_coverage_to_the_power_of_the_layers() {
        // thresholded with the layered alpha: the fraction of fragments that pass is 1 - (1 - a)^n, i.e. the background shows (1 - a)^n
        let (a, layers) = (0.62f32, 3.0f32);
        let alpha = 1.0 - (1.0 - a).powf(layers);
        let n = 40_000u32;
        let drawn = (0..n)
            .filter(|&i| {
                let h = lowbias32(i);
                alpha > hashed_threshold(0, 1, [(h & 0x3ff) as f32, ((h >> 10) & 0x3ff) as f32], 1.4)
            })
            .count() as f32
            / n as f32;
        assert!((drawn - alpha).abs() < 0.03, "{drawn} drawn, {alpha} wanted");
    }
}
