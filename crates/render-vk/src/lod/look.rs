//! LK-3: the CPU mirrors of the foliage maths of `shaders/lod.wgsl` (docs/extensions/lod/LOOK-IMPL.md, "LK-3 Foliage"), unit-tested: the cell hash, the hashed-alpha
//! threshold (Wyman and McGuire's remap of the lerp of two hash levels), and the layers of leaves a face stands for. Every constant is also checked against the
//! shader's source text.

/// The shade of the leaves seen through a hole of a point-sampled leaf face.
pub const BEHIND_SHADE: f32 = 0.8;
/// The most layers of foliage a face counts.
pub const LAYERS_MAX: f32 = 8.0;

/// Slice 5 (user 2026-11-16: real plants in the first ~96 blocks of LOD, the grass tint beyond): the plants' band begins at the real chunks' edge. The cards have their full weight
/// up to [`BAND_FULL`] blocks beyond it, fade out (hashed) to nothing at [`BAND_END`], where the cull drops them; the ground's plant-cover tint takes over with the same smoothstep.
pub const BAND_FULL: f32 = 64.0;
pub const BAND_END: f32 = 96.0;

/// The band as Chebyshev distances from the camera (blocks), `(full, end)`: the real chunks' radius (the mean distance from the camera to the four sides of the plan's cover, 0
/// without a cover) plus [`BAND_FULL`] / [`BAND_END`]. The shader measures `max(|rel.x|, |rel.z|)` against it.
pub fn band(cover: Option<[i32; 4]>, cam_x: f64, cam_z: f64) -> (f32, f32) {
    let radius = cover.map_or(0.0, |[x0, z0, x1, z1]| ((cam_x - x0 as f64) + (x1 as f64 - cam_x) + (cam_z - z0 as f64) + (z1 as f64 - cam_z)) / 4.0).max(0.0) as f32;
    (radius + BAND_FULL, radius + BAND_END)
}

/// The weight of a card `d` blocks (Chebyshev) from the camera in a band `(full, end)`, the shader's `card_w`: `1 - smoothstep(full, end, d)`. The ground's tint weight is `1 - ` this.
pub fn card_weight(d: f32, band: (f32, f32)) -> f32 {
    let t = ((d - band.0) / (band.1 - band.0)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// LK-6: the corner of a card in voxel units, the shader's card geometry. `card` 0 = the diagonal from (0.05, 0.05) to (0.95, 0.95), 1 = the one from (0.05, 0.95) to (0.95, 0.05)
/// (vanilla's `drawCrossedSquares`: `0.5 +- 0.45`); `back` = the eye is behind the card's plane, so the corners run the other way and the card still winds counter-clockwise
/// seen from the eye. Corners 0..3 are bottom start, bottom end, top end, top start along the card.
pub fn card_corner(card: u32, back: bool, c: usize) -> [f32; 3] {
    let (cu, cv) = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)][c];
    let cu = if back { 1.0 - cu } else { cu };
    let t = 0.05 + 0.9 * cu;
    if card == 0 {
        [t, cv, t]
    } else {
        [t, cv, 1.0 - t]
    }
}

/// LK-6: whether the eye (a vector from the card's voxel centre to the camera, x z) is behind the card's front side: the front normal of card 0 is (-1, 0, 1), of card 1 (1, 0, 1).
pub fn card_eye_behind(card: u32, eye_x: f32, eye_z: f32) -> bool {
    let n = if card == 0 { (-1.0, 1.0) } else { (1.0, 1.0) };
    n.0 * eye_x + n.1 * eye_z < 0.0
}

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

/// LK-5: what one opaque neighbour takes off a corner's ambient occlusion (vanilla: `ao_light` 0.2 for a solid block against 1.0, averaged with the open voxel
/// in front of the face and three neighbours: `1 - 0.2 k`).
pub const AO_STEP: f32 = 0.2;

/// The shader's `ao_corner`: the two side voxels and the diagonal one in the layer in front of a face corner (true = opaque); both sides solid count as three.
pub fn ao_corner(s1: bool, s2: bool, c: bool) -> f32 {
    let k = s1 as u32 + s2 as u32 + if s1 && s2 { 1 } else { c as u32 };
    1.0 - AO_STEP * k as f32
}

/// The shader's `ao_ramp`: the interpolation parameter of one axis at fraction `f` (0..1) of a voxel of `s` blocks: vanilla's gradient over the first and last
/// half block, flat (the mean of the two corners) in between.
pub fn ao_ramp(f: f32, s: f32) -> f32 {
    if f < 0.5 {
        (f * s).min(0.5)
    } else {
        1.0 - ((1.0 - f) * s).min(0.5)
    }
}

/// The shader's `ao_raw` for the face `face` of the voxel `owner` (section-local) at fraction `f` (along the face's first and second axis) of the voxel, `scale`
/// blocks a voxel; `opaque` answers the occupancy of a voxel.
pub fn ao_face(opaque: &dyn Fn([i32; 3]) -> bool, owner: [i32; 3], face: u8, f: [f32; 2], scale: f32) -> f32 {
    let (au, av, an) = mc_lod::mesh::face_axes(face);
    let mut front = owner;
    front[an] += if mc_lod::mesh::face_positive(face) { 1 } else { -1 };
    let at = |du: i32, dv: i32| {
        let mut p = front;
        p[au] += du;
        p[av] += dv;
        opaque(p)
    };
    let c00 = ao_corner(at(-1, 0), at(0, -1), at(-1, -1));
    let c10 = ao_corner(at(1, 0), at(0, -1), at(1, -1));
    let c01 = ao_corner(at(-1, 0), at(0, 1), at(-1, 1));
    let c11 = ao_corner(at(1, 0), at(0, 1), at(1, 1));
    let (u, v) = (ao_ramp(f[0], scale), ao_ramp(f[1], scale));
    let lo = c00 + (c10 - c00) * u;
    let hi = c01 + (c11 - c01) * u;
    lo + (hi - lo) * v
}

/// V2 level morph (docs/extensions/lod/MORPH.md): the CPU mirror of `lod.wgsl` `morph_weight` and the two uniform lanes it reads.
///
/// The cull draws a column node at level L where its nearest point is at least `a_L = 2^L / sel` blocks away (horizontal, Euclidean), `sel` = quality / focal; so the
/// land of level L hands over to level L + 1 at `ds = 2 * 2^L / sel`. A column top of level L has moved the whole way to its parent's top (weight 1) from
/// [`MORPH_END`] `* ds` of Chebyshev distance: every point at `ds` or more (Euclidean) is beyond `ds / sqrt(2) = 0.707 ds`, so wherever the parent level is drawn
/// beside it the two agree. It has not moved (weight 0) up to [`morph_start`] `* ds`: a level-L node beside finer land is next to a split node nearer than `ds / 2`,
/// so its vertices on that border are within `ds / 2` plus that node's diagonal (`32 sqrt(2)` voxels).
pub const MORPH_END: f32 = 0.7;
/// The ramp never starts later than this fraction of the switch distance (a coarse `lod_quality` keeps a band at least 0.04 ds wide; the skirts cover the rest).
pub const MORPH_START_MAX: f32 = 0.66;
/// The guard: no morph within [`MORPH_GUARD0`] blocks (Chebyshev) of the square of the real chunks, the whole morph from [`MORPH_GUARD1`] (level 0 meets the real
/// blocks unmoved).
pub const MORPH_GUARD0: f32 = 16.0;
pub const MORPH_GUARD1: f32 = 32.0;

/// The two lanes of the pass' uniform block (`Frame.morph`, `Frame.cover`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MorphLanes {
    /// x: quality / focal (the cull's `sel.x`), y: the blocks a voxel of the top level spans, z: [`morph_start`], w: on (0 / 1).
    pub sel: [f32; 4],
    /// The square of the real chunks relative to the camera, blocks `(x0, z0, x1, z1)`; zeros without one.
    pub cover: [f32; 4],
}

impl MorphLanes {
    /// No morph: every weight is 0, the picture is the unmorphed one.
    pub const OFF: MorphLanes = MorphLanes { sel: [0.0; 4], cover: [0.0; 4] };
}

/// Where the ramp starts, as a fraction of the switch distance (see [`MORPH_END`]).
pub fn morph_start(sel: f32) -> f32 {
    (0.5 + 16.0 * std::f32::consts::SQRT_2 * sel).min(MORPH_START_MAX)
}

/// The lanes of a frame: the selection of the plan (the same `quality / focal` expression as `cull.rs` writes to the walk) and the camera.
pub fn morph_lanes(quality_px: f32, focal_px: f32, top_level: u32, cover: Option<[i32; 4]>, cam_x: f64, cam_z: f64) -> MorphLanes {
    let sel = quality_px / focal_px.max(1.0);
    if sel.is_nan() || sel <= 0.0 {
        return MorphLanes::OFF;
    }
    let cover = cover.map_or([0.0; 4], |[x0, z0, x1, z1]| [(x0 as f64 - cam_x) as f32, (z0 as f64 - cam_z) as f32, (x1 as f64 - cam_x) as f32, (z1 as f64 - cam_z) as f32]);
    MorphLanes { sel: [sel, (1u32 << top_level.min(15)) as f32, morph_start(sel), 1.0], cover }
}

/// The shader's `morph_weight`: `h` the camera-relative horizontal position (blocks), `scale` the blocks a voxel of the quad's level spans.
pub fn morph_weight(h: [f32; 2], scale: f32, l: &MorphLanes) -> f32 {
    if l.sel[3] < 0.5 || scale >= l.sel[1] {
        return 0.0;
    }
    let ds = 2.0 * scale / l.sel[0];
    let band = ((h[0].abs().max(h[1].abs()) / ds - l.sel[2]) / (MORPH_END - l.sel[2])).clamp(0.0, 1.0);
    let gap = (l.cover[0] - h[0]).max(h[0] - l.cover[2]).max((l.cover[1] - h[1]).max(h[1] - l.cover[3]));
    let guard = ((gap - MORPH_GUARD0) / (MORPH_GUARD1 - MORPH_GUARD0)).clamp(0.0, 1.0);
    band.min(guard)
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

    #[test]
    fn the_ao_constants_and_axes_are_the_shaders() {
        let s = shader();
        assert!(s.contains(&format!("const AO_STEP: f32 = {AO_STEP:?};")));
        assert!(s.contains(&format!("const OCC_EDGE: i32 = {};", mc_lod::mesh::OCC_DIM)));
        // the face axes of the shader are mesh.rs's `face_axes`
        assert!(s.contains("var au_of = array<u32, 6>(0u, 0u, 0u, 0u, 2u, 2u);") && s.contains("var av_of = array<u32, 6>(2u, 2u, 1u, 1u, 1u, 1u);") && s.contains("var an_of = array<u32, 6>(1u, 1u, 2u, 2u, 0u, 0u);"));
        for f in 0..6u8 {
            let (au, av, an) = mc_lod::mesh::face_axes(f);
            assert_eq!([au, av, an], [[0, 0, 0, 0, 2, 2][f as usize], [2, 2, 1, 1, 1, 1][f as usize], [1, 1, 2, 2, 0, 0][f as usize]]);
        }
        // the corner rule and the ramp are written the same way
        assert!(s.contains("return 1.0 - AO_STEP * (s1 + s2 + select(c, 1.0, s1 + s2 > 1.5));"));
        assert!(s.contains("return select(1.0 - min((1.0 - f) * s, 0.5), min(f * s, 0.5), f < 0.5);"));
        // the occupancy's bit index is mesh.rs's `occ_index`
        assert!(s.contains("let i = u32((c.x + 1) + OCC_EDGE * ((c.z + 1) + OCC_EDGE * (c.y + 1)));"));
        assert_eq!(mc_lod::mesh::occ_index(0, 0, 0), 1 + 34 + 34 * 34);
        assert_eq!(mc_lod::mesh::occ_index(32, 32, 32), 34 * 34 * 34 - 1);
    }

    #[test]
    fn the_plants_band_starts_at_the_real_chunks_edge_and_ends_96_blocks_beyond_it() {
        // the camera in the middle of a 16-chunk cover (radius 128): the band is 192 .. 224 blocks from the camera
        let cover = Some([-128, -128, 128, 128]);
        assert_eq!(band(cover, 0.0, 0.0), (128.0 + BAND_FULL, 128.0 + BAND_END));
        // off-centre: the mean of the four sides is still the radius of a square cover
        assert_eq!(band(cover, 40.0, -30.0), (192.0, 224.0));
        // no cover: the band is measured from the camera itself
        assert_eq!(band(None, 5.0, 5.0), (BAND_FULL, BAND_END));
        // a camera outside its cover (a stale plan) never gives a negative radius
        assert!(band(Some([0, 0, 16, 16]), 1000.0, 1000.0).0 >= BAND_FULL);
        let b = band(cover, 0.0, 0.0);
        assert_eq!(card_weight(b.0 - 1.0, b), 1.0);
        assert_eq!(card_weight(b.0, b), 1.0);
        assert_eq!(card_weight(b.1, b), 0.0);
        assert_eq!(card_weight(b.1 + 50.0, b), 0.0);
        assert!((card_weight((b.0 + b.1) / 2.0, b) - 0.5).abs() < 1e-6);
        let mut last = 1.0;
        for i in 0..=100 {
            let w = card_weight(b.0 + (b.1 - b.0) * i as f32 / 100.0, b);
            assert!(w <= last + 1e-6 && (0.0..=1.0).contains(&w), "the weight only falls");
            last = w;
        }
        // the shader writes the same: card weight 1 - smoothstep(ao.y, ao.z, Chebyshev distance), the tint takes the smoothstep itself
        let s = shader();
        assert!(s.contains("card_w = 1.0 - smoothstep(frame.ao.y, frame.ao.z, max(abs(in.rel.x), abs(in.rel.z)));"));
        assert!(s.contains("let tw = smoothstep(frame.ao.y, frame.ao.z, max(abs(in.rel.x), abs(in.rel.z)));"));
        // the jitter constants are mc-lod's: 0.5 / 15 for x and z, 0.2 / 15 for y
        assert!(s.contains("const JITTER_XZ: f32 = 0.5 / 15.0;") && s.contains("const JITTER_Y: f32 = 0.2 / 15.0;"));
        assert!((mc_lod::mesh::card_jitter_xz(15) - 0.25).abs() < 1e-6 && (mc_lod::mesh::card_jitter_xz(0) + 0.25).abs() < 1e-6);
        assert!(mc_lod::mesh::card_jitter_y(15).abs() < 1e-6 && (mc_lod::mesh::card_jitter_y(0) + 0.2).abs() < 1e-6);
        // the tall grass tile the far ground takes its colour from: state 31 << 4 | 1
        assert!(s.contains("const PLANT_STATE: u32 = 497u;") && 31 * 16 + 1 == 497);
    }

    /// The signed area of the quad (corners 0 1 2 3) seen from `eye` projected on the x / z plane with y up: positive = counter-clockwise from the eye.
    fn winds_ccw_from(card: u32, back: bool, eye: [f32; 3]) -> bool {
        // 3D: the normal of the triangle 0 1 2 against the vector to the eye
        let p: Vec<[f32; 3]> = (0..4).map(|c| card_corner(card, back, c)).collect();
        let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let v = [eye[0] - p[0][0], eye[1] - p[0][1], eye[2] - p[0][2]];
        n[0] * v[0] + n[1] * v[1] + n[2] * v[2] > 0.0
    }

    #[test]
    fn a_card_always_faces_the_eye_from_both_sides() {
        for card in 0..2 {
            for eye in [[5.0, 0.5, 0.0], [-5.0, 0.5, 0.0], [0.0, 0.5, 5.0], [0.0, 0.5, -5.0], [4.0, 3.0, 5.0], [-4.0, 1.0, 5.0], [4.0, 1.0, -5.0], [-4.0, 1.0, -5.0]] {
                // the eye relative to the voxel centre (0.5, 0.5)
                let behind = card_eye_behind(card, eye[0], eye[2]);
                let e = [eye[0] + 0.5, eye[1], eye[2] + 0.5];
                assert!(winds_ccw_from(card, behind, e), "card {card} eye {eye:?} behind {behind}");
            }
        }
        // the corners stay inside the voxel: 0.05..0.95 in x and z, 0..1 high
        for card in 0..2 {
            for c in 0..4 {
                let p = card_corner(card, false, c);
                assert!(p[0] >= 0.05 - 1e-6 && p[0] <= 0.95 + 1e-6 && p[2] >= 0.05 - 1e-6 && p[2] <= 0.95 + 1e-6 && (0.0..=1.0).contains(&p[1]));
            }
        }
    }

    #[test]
    fn a_corner_takes_vanillas_four_values() {
        assert_eq!(ao_corner(false, false, false), 1.0);
        assert!((ao_corner(true, false, false) - 0.8).abs() < 1e-6 && (ao_corner(false, true, false) - 0.8).abs() < 1e-6);
        assert!((ao_corner(false, false, true) - 0.8).abs() < 1e-6);
        assert!((ao_corner(true, false, true) - 0.6).abs() < 1e-6);
        // both sides solid: darkest whatever the diagonal says
        assert!((ao_corner(true, true, false) - 0.4).abs() < 1e-6 && (ao_corner(true, true, true) - 0.4).abs() < 1e-6);
        // vanilla's own arithmetic: the mean of the open voxel in front (1.0) and the three samples (0.2 solid / 1.0 open)
        for m in 0..8u32 {
            let (s1, s2, c) = (m & 1 != 0, m & 2 != 0, m & 4 != 0);
            let v = |solid: bool| if solid { 0.2f32 } else { 1.0 };
            let vanilla = (1.0 + v(s1) + v(s2) + v(s1 && s2 || c)) / 4.0;
            assert!((ao_corner(s1, s2, c) - vanilla).abs() < 1e-6, "{s1} {s2} {c}");
        }
    }

    #[test]
    fn the_ramp_is_one_block_wide_at_every_scale() {
        // a one-block voxel: the plain bilinear parameter
        for f in [0.0f32, 0.2, 0.5, 0.8, 1.0] {
            assert!((ao_ramp(f, 1.0) - f).abs() < 1e-6, "{f}");
        }
        // an 8-block voxel: from the edge the ramp covers half a block (f up to 1/16), then holds the middle
        assert_eq!(ao_ramp(0.0, 8.0), 0.0);
        assert!((ao_ramp(1.0 / 16.0, 8.0) - 0.5).abs() < 1e-6);
        assert_eq!(ao_ramp(0.3, 8.0), 0.5);
        assert!((ao_ramp(1.0 - 1.0 / 16.0, 8.0) - 0.5).abs() < 1e-6);
        assert_eq!(ao_ramp(1.0, 8.0), 1.0);
        let mut last = 0.0;
        for i in 0..=100 {
            let r = ao_ramp(i as f32 / 100.0, 4.0);
            assert!(r >= last - 1e-6);
            last = r;
        }
    }

    #[test]
    fn the_inner_corner_of_an_l_wall_darkens_to_the_darkest_value_and_a_flat_floor_has_none() {
        // a floor (y <= 0 solid) with a wall (x >= 5 solid): the +Y face of the floor voxel (4, 0, 2) touches the wall on its +x side
        let solid = |p: [i32; 3]| p[1] <= 0 || p[0] >= 5;
        // (u along x, v along z) at the wall edge: the side and the diagonal voxels in front of that corner are wall: k = 2
        let at_wall = ao_face(&solid, [4, 0, 2], 1, [1.0, 0.5], 1.0);
        assert!((at_wall - 0.6).abs() < 1e-6, "{at_wall}");
        // the far side of the voxel is open
        assert_eq!(ao_face(&solid, [4, 0, 2], 1, [0.0, 0.5], 1.0), 1.0);
        // a floor away from the wall
        assert_eq!(ao_face(&solid, [0, 0, 0], 1, [0.5, 0.5], 1.0), 1.0);
        // the floor corner of a pit: both sides of the corner at (u = 1, v = 0) solid: the darkest, 0.4
        let pit = |p: [i32; 3]| p[1] <= 0 || (p[1] == 1 && (p[0] >= 5 || p[2] <= -1));
        assert!((ao_face(&pit, [4, 0, 0], 1, [1.0, 0.0], 1.0) - 0.4).abs() < 1e-6);
        // a coarse voxel keeps the gradient one block wide: at its middle, the mean of the four corners
        let mid = ao_face(&pit, [4, 0, 0], 1, [0.5, 0.5], 8.0);
        let corners: f32 = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].iter().map(|&(u, v)| ao_face(&pit, [4, 0, 0], 1, [u, v], 1.0)).sum::<f32>() / 4.0;
        assert!((mid - corners).abs() < 1e-6, "{mid} vs {corners}");
        // ... and next to its edge the full gradient is there
        assert!((ao_face(&pit, [4, 0, 0], 1, [1.0, 0.0], 8.0) - 0.4).abs() < 1e-6);
    }

    #[test]
    fn every_face_direction_reads_its_own_front_layer() {
        // one solid voxel beside a bottom face: the -Y face of (0, 0, 0) with the solid one in front (below) and to the side
        let solid = |p: [i32; 3]| p == [1, -1, 0];
        // face 0 (-Y): axes x, z; the voxel at x + 1 in the front layer darkens the u = 1 corners
        let a = ao_face(&solid, [0, 0, 0], 0, [1.0, 0.5], 1.0);
        assert!((a - 0.8).abs() < 1e-6, "{a}");
        // the +X face of (0, 0, 0) with a solid voxel in front (+x) and above: axes z, y
        let side = |p: [i32; 3]| p == [1, 1, 0];
        assert!((ao_face(&side, [0, 0, 0], 5, [0.5, 1.0], 1.0) - 0.8).abs() < 1e-6);
    }
}

#[cfg(test)]
mod morph_tests {
    use super::*;

    fn shader() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/lod.wgsl")).unwrap().replace("\r\n", "\n")
    }

    fn lanes(quality: f32) -> MorphLanes {
        morph_lanes(quality, 771.0, 5, None, 0.5, 0.5)
    }

    #[test]
    fn the_morph_constants_and_formula_are_the_shaders() {
        let s = shader();
        assert!(s.contains(&format!("const MORPH_END: f32 = {MORPH_END:?};")));
        assert!(s.contains(&format!("const MORPH_GUARD0: f32 = {MORPH_GUARD0:?};")));
        assert!(s.contains(&format!("const MORPH_GUARD1: f32 = {MORPH_GUARD1:?};")));
        assert!(s.contains("let ds = 2.0 * scale / frame.morph.x;"));
        assert!(s.contains("return min(band, guard);"));
        // the bytes are mc-lod's
        assert_eq!((mc_lod::morph::MORPH_TOP, mc_lod::morph::MORPH_WALL, mc_lod::mesh::SKIRT_BIOME), (0xF0, 0xE0, 0xFE));
        assert!(s.contains("(mb & 0xFCu) == 0xF0u") && s.contains("(mb & 0xF0u) == 0xE0u") && s.contains("mb != 0xFEu"));
    }

    #[test]
    fn the_lanes_carry_the_culls_selection() {
        let l = morph_lanes(2.0, 771.0, 5, Some([-512, -512, 512, 512]), 10.25, -3.5);
        assert_eq!(l.sel[0], 2.0f32 / 771.0f32.max(1.0), "the cull's expression, bit for bit");
        assert_eq!(l.sel[1], 32.0);
        assert_eq!(l.sel[3], 1.0);
        assert_eq!(l.cover, [-522.25, -508.5, 501.75, 515.5]);
        assert_eq!(morph_lanes(0.0, 771.0, 5, None, 0.0, 0.0), MorphLanes::OFF);
        assert_eq!(morph_weight([5000.0, 0.0], 1.0, &MorphLanes::OFF), 0.0);
    }

    #[test]
    fn a_top_has_arrived_wherever_the_parent_level_can_be_drawn() {
        for quality in [1.0f32, 2.0, 4.0] {
            let l = lanes(quality);
            for level in 0..4u32 {
                let scale = (1u32 << level) as f32;
                let ds = 2.0 * scale / l.sel[0];
                for k in 0..=90 {
                    let a = (k as f32).to_radians();
                    for r in [1.0f32, 1.01, 1.3, 2.5] {
                        let h = [a.cos() * ds * r, a.sin() * ds * r];
                        assert_eq!(morph_weight(h, scale, &l), 1.0, "quality {quality} level {level} angle {k} r {r}");
                        assert_eq!(morph_weight([-h[0], h[1]], scale, &l), 1.0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_top_has_not_moved_wherever_finer_land_can_border_it() {
        for quality in [1.0f32, 2.0, 4.0] {
            let l = lanes(quality);
            assert!(l.sel[2] < MORPH_START_MAX, "the start is not capped at these qualities");
            for level in 1..4u32 {
                let scale = (1u32 << level) as f32;
                let ds = 2.0 * scale / l.sel[0];
                // (a split node of this level is nearer than ds / 2; its far corner is one diagonal further)
                let far = (ds / 2.0 + 32.0 * std::f32::consts::SQRT_2 * scale) * 0.999;
                for k in 0..=90 {
                    let a = (k as f32).to_radians();
                    assert_eq!(morph_weight([a.cos() * far, a.sin() * far], scale, &l), 0.0, "quality {quality} level {level} angle {k}");
                }
            }
        }
    }

    #[test]
    fn the_weight_is_affine_along_an_axis_aligned_edge_inside_the_ramp() {
        let l = lanes(2.0);
        let ds = 2.0 / l.sel[0];
        // an edge along x at a fixed z, inside the ramp and on one side of the diagonal: the midpoint is the mean of the ends
        let (x0, x1, z) = (0.58 * ds, 0.58 * ds + 32.0, 100.0);
        let (w0, w1, wm) = (morph_weight([x0, z], 1.0, &l), morph_weight([x1, z], 1.0, &l), morph_weight([(x0 + x1) / 2.0, z], 1.0, &l));
        assert!(w0 > 0.0 && w1 < 1.0 && w1 > w0);
        assert!((wm - (w0 + w1) / 2.0).abs() < 1e-5);
        // and constant along an edge that runs across the distance's axis
        assert_eq!(morph_weight([x0, -50.0], 1.0, &l), morph_weight([x0, 80.0], 1.0, &l));
    }

    #[test]
    fn the_guard_keeps_level_0_unmoved_beside_the_real_chunks_and_the_top_level_never_moves() {
        // render distance 32: the real chunks reach 512 blocks; level 0 switches at 771
        let l = morph_lanes(2.0, 771.0, 5, Some([-512, -512, 512, 512]), 0.0, 0.0);
        assert_eq!(morph_weight([520.0, 0.0], 1.0, &l), 0.0, "8 blocks beyond the real edge");
        assert_eq!(morph_weight([528.0, 300.0], 1.0, &l), 0.0, "16 blocks beyond");
        let half = morph_weight([536.0, 0.0], 1.0, &l);
        assert!((half - 0.5).abs() < 1e-4, "the guard's half way: {half}");
        assert_eq!(morph_weight([545.0, 545.0], 1.0, &l), 1.0, "the diagonal, where the switch circle (771) comes nearest to the square");
        assert_eq!(morph_weight([771.0, 0.0], 1.0, &l), 1.0);
        // inside the square (the cover mask cuts those columns anyway)
        assert_eq!(morph_weight([100.0, 100.0], 1.0, &l), 0.0);
        // the top level has no parent
        assert_eq!(morph_weight([1.0e6, 0.0], 32.0, &l), 0.0);
        assert!(morph_weight([1.0e6, 0.0], 16.0, &l) == 1.0);
    }
}
