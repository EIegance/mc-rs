//! LK-3: the CPU mirrors of the foliage maths of `shaders/lod.wgsl` (docs/extensions/lod/LOOK-IMPL.md, "LK-3 Foliage"), unit-tested: the cell hash, the hashed-alpha
//! threshold (Wyman and McGuire's remap of the lerp of two hash levels), and the layers of leaves a face stands for. Every constant is also checked against the
//! shader's source text.

/// The shade of the leaves seen through a hole of a point-sampled leaf face.
pub const BEHIND_SHADE: f32 = 0.8;
/// The most layers of foliage a face counts.
pub const LAYERS_MAX: f32 = 8.0;

/// Slice 5 (user 2026-11-16: real plants in the first ~96 blocks of LOD, the grass tint beyond; user 2026-11-25: "in near lods its probably cheap enough just to render the whole tall grass": 160 blocks): the plants' band begins at the real chunks' edge. The cards have their full weight
/// up to [`BAND_FULL`] blocks beyond it, fade out (hashed) to nothing at [`BAND_END`], where the cull drops them; the ground's plant-cover tint takes over with the same smoothstep.
pub const BAND_FULL: f32 = 128.0;
pub const BAND_END: f32 = 160.0;

/// The band as Chebyshev distances from the camera (blocks), `(full, end)`: the real chunks' radius (the mean distance from the camera to the four sides of the plan's cover, 0
/// without a cover) plus [`BAND_FULL`] / [`BAND_END`]. The shader measures `max(|rel.x|, |rel.z|)` against it.
pub fn band(cover: Option<[i32; 4]>, cam_x: f64, cam_z: f64) -> (f32, f32) {
    let radius = cover.map_or(0.0, |[x0, z0, x1, z1]| ((cam_x - x0 as f64) + (x1 as f64 - cam_x) + (cam_z - z0 as f64) + (z1 as f64 - cam_z)) / 4.0).max(0.0) as f32;
    (radius + BAND_FULL, radius + BAND_END)
}

/// The plants' band ended where the level morph starts: a level-0 card is never lifted, so past the morph's start (level 0: `morph_start(sel) * 2 / sel` blocks, Chebyshev)
/// a risen top (up to 3 blocks) would bury the grass and flowers on it. The band `(full, end)` of [`band`] keeps its radius and is squeezed (full and end together) so
/// that `end` is at most the morph's start, never closer than 16 blocks to the real chunks' radius. `sel` is the cull's `quality / focal`; no selection = unchanged.
pub fn band_under_morph(b: (f32, f32), quality_px: f32, focal_px: f32) -> (f32, f32) {
    let sel = quality_px / focal_px.max(1.0);
    if sel.is_nan() || sel <= 0.0 {
        return b;
    }
    let start = morph_start(sel) * 2.0 / sel;
    if b.1 <= start {
        return b;
    }
    let radius = b.0 - BAND_FULL;
    let end = start.max(radius + 16.0);
    (radius + BAND_FULL * (end - radius) / BAND_END, end)
}

/// The weight of a card `d` blocks (Chebyshev) from the camera in a band `(full, end)`, the shader's `card_w`: `1 - smoothstep(full, end, d)`. The ground's tint weight is `1 - ` this.
pub fn card_weight(d: f32, band: (f32, f32)) -> f32 {
    let t = ((d - band.0) / (band.1 - band.0)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// lod-fix-e (far tall grass): the height of a card at the end of the plants' band, in blocks (the shader's `CARD_FAR_HEIGHT`), and how far its texel contrast flattens toward the
/// tile's mean colour there (`CARD_FLATTEN`). With the hashed fade and the ground's plant-cover tint they make the far field read as one tone, not as standing cards.
pub const CARD_FAR_HEIGHT: f32 = 0.4;
pub const CARD_FLATTEN: f32 = 0.7;

/// LOD-SNOWGRASS (user 2026-11-25, far snow shimmers): a far snow top that is thinner than [`SNOW_THIN0`] pixels on the screen (a tier of a canopy seen at a grazing angle) keeps only
/// [`SNOW_THIN_KEEP`] of its white and the sides around it carry the rest (at most [`SNOW_THIN_SIDE`]); from [`SNOW_THIN1`] pixels up the top is the flat white as before. The
/// shader's `snow_thin` and its `thick` (the voxel's size times the sine of the view elevation, over the blocks a pixel spans square to the face).
pub const SNOW_THIN0: f32 = 0.4;
pub const SNOW_THIN1: f32 = 2.0;
pub const SNOW_THIN_KEEP: f32 = 0.15;
pub const SNOW_THIN_SIDE: f32 = 0.6;
/// A thin top of any other bright block (snow layers, snow, sand) is dimmed by up to this factor, by how far its luminance lies over [`SNOW_BRIGHT0`] .. [`SNOW_BRIGHT1`].
pub const SNOW_THIN_DIM: f32 = 0.4;
pub const SNOW_BRIGHT0: f32 = 0.65;
pub const SNOW_BRIGHT1: f32 = 0.9;

/// LOD-PT22-SHADE (user 2026-11-26): the shader's `TEXEL_RATE_MAX`: point sampling and a leaf's per-texel holes last only while a pixel spans at most this many texels.
pub const TEXEL_RATE_MAX: f32 = 1.0;

/// Whether a face is point-sampled (the shader's `tier_a` without the mip / far-leaf gates): by the tier limit (`tier_a_rate`, texels a pixel; a foliage face is capped at
/// [`TEXEL_RATE_MAX`]) or inside the real-terrain match zone (`near_zone`), which holds only while a texel is a pixel or more.
pub fn point_sampled(rate: f32, tier_a_rate: f32, near_zone: bool, foliage: bool) -> bool {
    let limit = if foliage { tier_a_rate.min(TEXEL_RATE_MAX) } else { tier_a_rate };
    rate <= limit || (near_zone && rate <= TEXEL_RATE_MAX)
}

/// Whether the holes of an open leaf (levels 0..2, not a card) are cut: only while a texel is a pixel or more; beyond it the opaque, coverage-shaded far-leaf path.
pub fn leaf_holes_open(rate: f32) -> bool {
    rate <= TEXEL_RATE_MAX
}

/// The extent of a merged top quad (`ex` blocks along x, `ez` along z) toward the camera at the horizontal offset (`rel_x`, `rel_z`): the shader's `top_ext`.
pub fn top_extent_toward(ex: f32, ez: f32, rel_x: f32, rel_z: f32) -> f32 {
    let (x, z) = (rel_x + 1e-6, rel_z);
    let l = (x * x + z * z).sqrt();
    (x / l).abs() * ex + (z / l).abs() * ez
}

/// The thickness of a top in pixels: `extent` blocks toward the camera times the sine of the view elevation over the blocks a pixel spans (`px_blocks`, the smaller gradient).
/// The shader's `thick_quad` (`extent` = [`top_extent_toward`]); the old per-voxel `thick` is the same with the voxel's size as the extent.
pub fn top_thickness(extent: f32, rel_y: f32, dist: f32, px_blocks: f32) -> f32 {
    extent * rel_y.abs() / dist.max(1e-3) / px_blocks.max(1e-6)
}

/// The factor a thin white leaf cap's colour is multiplied by (ground tops take none): 1 for a thick one or a dark one.
pub fn thin_top_dim(thick: f32, lum: f32) -> f32 {
    let b = ((lum - SNOW_BRIGHT0) / (SNOW_BRIGHT1 - SNOW_BRIGHT0)).clamp(0.0, 1.0);
    let bright = b * b * (3.0 - 2.0 * b);
    1.0 + (SNOW_THIN_DIM - 1.0) * (1.0 - snow_thin(thick)) * bright
}

/// 0 for a snow top under [`SNOW_THIN0`] pixels thick, 1 from [`SNOW_THIN1`] (smoothstep between).
pub fn snow_thin(thick: f32) -> f32 {
    let t = ((thick - SNOW_THIN0) / (SNOW_THIN1 - SNOW_THIN0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The white weight a snow top of `thick` pixels keeps (a share of its cap), and the share of white a side of the same voxel takes over.
pub fn snow_thin_weights(thick: f32) -> (f32, f32) {
    let thin = snow_thin(thick);
    (SNOW_THIN_KEEP + (1.0 - SNOW_THIN_KEEP) * thin, (thick * (1.0 - thin) / (1.0 - thick).max(0.25)).min(SNOW_THIN_SIDE))
}

/// The share of the band's fade a card at `d` blocks (Chebyshev) has gone through: the ground tint's weight, `1 - card_weight`; 0 without a band (`band.1 <= 0`).
pub fn far_fade(d: f32, band: (f32, f32)) -> f32 {
    if band.1 <= 0.0 {
        0.0
    } else {
        1.0 - card_weight(d, band)
    }
}

/// The shader's card height scale at `d`: 1 inside the band's full part, [`CARD_FAR_HEIGHT`] at its end (the card sinks into the ground it fades to).
pub fn card_height_scale(d: f32, band: (f32, f32)) -> f32 {
    1.0 - (1.0 - CARD_FAR_HEIGHT) * far_fade(d, band)
}

/// The mix weight of a card's colour toward its tile's mean colour at `d` (the shader's `cw * CARD_FLATTEN`).
pub fn card_flatten(d: f32, band: (f32, f32)) -> f32 {
    far_fade(d, band) * CARD_FLATTEN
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

/// V2 thin dither (docs/extensions/lod/MORPH.md, "Thin dither"): the CPU mirror of `lod.wgsl` `dither_keep` and the four uniform lanes it reads. Where a node hands
/// over to its parent, the cull draws both over a band in front of the switch distance `ds` ([`super::cull::CullPass::draw_role`]); per fragment the child keeps the
/// pixels whose threshold is at least `w` = [`dither_band`] (0 at [`super::cull::DITHER_START`] `* ds`, 1 at `ds`), the parent the others. The threshold is an 8 x 8
/// Bayer matrix over cells of the pixel's view direction (azimuth, elevation in world axes): one value per pixel whatever surface the fragment lies on, so the two
/// levels split every pixel exactly, and fixed to the world's directions, so a pan carries the pattern with the land.
///
/// The pattern's cell in pixels at the centre of the view (`MC_LOD_DITHER=<px>` changes it, `0` switches the dither off).
pub const DITHER_CELL_PX: f32 = 1.0;

/// The four lanes of the pass' uniform block (`Frame.dither`, `Frame.ray0`, `Frame.rayx`, `Frame.rayy`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DitherLanes {
    /// x: quality / focal (the cull's `sel.x`), y: the band's start ([`super::cull::DITHER_START`]; 0 = no band, the birth fade only), z: the angle of a pattern cell
    /// (radians; 0 = no pattern), w: 0.
    pub sel: [f32; 4],
    /// The view ray through framebuffer point (0, 0) (camera-relative world axes, the length of the centre's ray 1), and its change per pixel along x and y.
    pub ray0: [f32; 4],
    pub rayx: [f32; 4],
    pub rayy: [f32; 4],
}

impl DitherLanes {
    /// No dither: a child keeps every fragment, a fade copy none (the hard switch).
    pub const OFF: DitherLanes = DitherLanes { sel: [0.0; 4], ray0: [0.0; 4], rayx: [0.0; 4], rayy: [0.0; 4] };
}

/// LOD-HAZE (`lod_haze`, not vanilla): the haze's strength, the share of the fog colour mixed into the distant terrain at the fog's end (before the fog itself takes over).
pub const HAZE_STRENGTH: f32 = 0.8;

/// LOD-HAZE: the share of the fog colour mixed in at `beyond` blocks past the real terrain's edge, when the edge is `span` blocks from the fog's end: `strength * t^2`,
/// `t = beyond / span` in 0..1. Zero at the edge (so the real chunks and the haze meet without a step), monotonic, `strength` at the end (about 20 % halfway). The shader's
/// `haze_amount` is this function. `strength` 0 = off.
pub fn haze_amount(beyond: f32, span: f32, strength: f32) -> f32 {
    let t = (beyond / span.max(1.0)).clamp(0.0, 1.0);
    strength * t * t
}

/// `MC_LOD_DITHER`'s value as the pattern's cell (pixels), `None` = off: unset or not a number = [`DITHER_CELL_PX`], `0` (or below) = off.
pub fn dither_cell_of(v: Option<&str>) -> Option<f32> {
    match v.map(|s| s.trim().parse::<f32>()) {
        Some(Ok(px)) if px.is_finite() => (px > 0.0).then_some(px),
        _ => Some(DITHER_CELL_PX),
    }
}

/// `m = a * b` for column-major 4 x 4 matrices, in f64.
fn mat_mul(a: &[f32; 16], b: &[f32; 16]) -> [f64; 16] {
    let mut m = [0f64; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = (0..4).map(|k| a[k * 4 + r] as f64 * b[c * 4 + k] as f64).sum();
        }
    }
    m
}

/// The inverse of a column-major 4 x 4 matrix (Gauss-Jordan with partial pivoting), `None` when it is singular.
fn mat_inverse(m: &[f64; 16]) -> Option<[f64; 16]> {
    // (rows of [A | I], A[r][c] = m[c * 4 + r])
    let mut a = [[0f64; 8]; 4];
    for (r, row) in a.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().take(4).enumerate() {
            *v = m[c * 4 + r];
        }
        row[4 + r] = 1.0;
    }
    for col in 0..4 {
        let piv = (col..4).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        let d = a[col][col];
        for v in a[col].iter_mut() {
            *v /= d;
        }
        let pivot_row = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            let f = row[col];
            if r != col && f != 0.0 {
                for (v, p) in row.iter_mut().zip(pivot_row.iter()) {
                    *v -= f * p;
                }
            }
        }
    }
    let mut out = [0f64; 16];
    for (r, row) in a.iter().enumerate() {
        for (c, v) in row[4..].iter().enumerate() {
            out[c * 4 + r] = *v;
        }
    }
    Some(out)
}

/// `m * v` for a column-major 4 x 4 matrix.
fn mat_apply(m: &[f64; 16], v: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|r| (0..4).map(|c| m[c * 4 + r] * v[c]).sum())
}

/// The lanes of a frame: the selection of the plan (the cull's `quality / focal`), and the view-ray basis of the draw's framebuffer from the GL matrices (`proj`,
/// `mv`: column major, camera-relative, as the pass draws with) and the pass' viewport (`lod/mod.rs`: y = height, height negative, so framebuffer row 0 is the top).
/// The ray through framebuffer point `(x, y)` is `ray0 + x * rayx + y * rayy`: points unprojected at a fixed NDC depth are affine in the NDC for a perspective
/// projection, so the basis is exact. The cell is `cell_px` pixels at the centre of the view (`2 / (proj[5] * height)` radians a pixel there). Off when the
/// selection or the matrices give nothing.
pub fn dither_lanes(quality_px: f32, focal_px: f32, proj: &[f32; 16], mv: &[f32; 16], extent: [u32; 2], cell_px: f32) -> DitherLanes {
    let sel = quality_px / focal_px.max(1.0);
    if sel.is_nan() || sel <= 0.0 || cell_px.is_nan() || cell_px <= 0.0 || extent[0] == 0 || extent[1] == 0 || proj[5].is_nan() || proj[5] <= 0.0 {
        return DitherLanes::OFF;
    }
    let Some(inv) = mat_inverse(&mat_mul(proj, mv)) else { return DitherLanes::OFF };
    let (w, h) = (extent[0] as f64, extent[1] as f64);
    let ray = |px: f64, py: f64| -> Option<[f64; 3]> {
        let (nx, ny) = (2.0 * px / w - 1.0, 1.0 - 2.0 * py / h);
        let at = |nz: f64| {
            let v = mat_apply(&inv, [nx, ny, nz, 1.0]);
            (v[3].abs() > 1e-300).then(|| [v[0] / v[3], v[1] / v[3], v[2] / v[3]])
        };
        let (a, b) = (at(-1.0)?, at(0.0)?);
        Some([b[0] - a[0], b[1] - a[1], b[2] - a[2]])
    };
    let (Some(o), Some(x), Some(y), Some(c)) = (ray(0.0, 0.0), ray(1.0, 0.0), ray(0.0, 1.0), ray(w / 2.0, h / 2.0)) else { return DitherLanes::OFF };
    let k = 1.0 / (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if !k.is_finite() {
        return DitherLanes::OFF;
    }
    let lane = |v: [f64; 3]| [(v[0] * k) as f32, (v[1] * k) as f32, (v[2] * k) as f32, 0.0];
    let cell = cell_px as f64 * 2.0 / (proj[5] as f64 * h);
    DitherLanes {
        sel: [sel, super::cull::DITHER_START, cell as f32, 0.0],
        ray0: lane(o),
        rayx: lane([x[0] - o[0], x[1] - o[1], x[2] - o[2]]),
        rayy: lane([y[0] - o[0], y[1] - o[1], y[2] - o[2]]),
    }
}

/// The parent level's share of the band at `d` blocks (horizontal, Euclidean) from the camera, the switch distance `ds`: 0 up to `start * ds`, 1 from `ds`, and
/// between (V2-6) `1 - smoothstep(1, 1 / start, e)` of the parent's error `e = ds / d` (the shader's `band`, without the guard): no kink at either end of the band.
pub fn dither_band(d: f32, ds: f32, start: f32) -> f32 {
    let e = ds / d.max(0.001);
    let s = ((e - 1.0) / (1.0 / start - 1.0)).clamp(0.0, 1.0);
    1.0 - s * s * (3.0 - 2.0 * s)
}

/// The shader's `dither_weight`: `h` the camera-relative horizontal position (blocks), `scale` the blocks a voxel of the **child** level spans, `cover` the real
/// chunks' square relative to the camera ([`MorphLanes::cover`]; the guard of the morph: 0 within [`MORPH_GUARD0`] blocks).
pub fn dither_weight(h: [f32; 2], scale: f32, l: &DitherLanes, cover: &[f32; 4]) -> f32 {
    if l.sel[1] <= 0.0 {
        return 0.0;
    }
    let ds = 2.0 * scale / l.sel[0];
    let band = dither_band((h[0] * h[0] + h[1] * h[1]).sqrt(), ds, l.sel[1]);
    let gap = (cover[0] - h[0]).max(h[0] - cover[2]).max((cover[1] - h[1]).max(h[1] - cover[3]));
    let guard = ((gap - MORPH_GUARD0) / (MORPH_GUARD1 - MORPH_GUARD0)).clamp(0.0, 1.0);
    band.min(guard)
}

/// The 8 x 8 ordered-dither threshold, in (0, 1) (the shader's `dither_bayer8`, terrain.wgsl `bayer8`): the 64 values `(i + 0.5) / 64` once each over 8 x 8.
pub fn bayer8(x: u32, y: u32) -> f32 {
    let mut v = 0u32;
    for i in 0..3 {
        let (xb, yb) = ((x >> i) & 1, (y >> i) & 1);
        v = (v << 2) | (((xb ^ yb) << 1) | yb);
    }
    (v as f32 + 0.5) * (1.0 / 64.0)
}

/// The direction cell of a view ray: `floor(azimuth / cell)`, `floor(elevation / cell)`, azimuth = `atan2(x, z)`, elevation = `atan2(y, |xz|)` (world axes).
pub fn direction_cell(d: [f32; 3], cell: f32) -> [i32; 2] {
    let az = d[0].atan2(d[2]);
    let el = d[1].atan2((d[0] * d[0] + d[2] * d[2]).sqrt());
    [(az / cell).floor() as i32, (el / cell).floor() as i32]
}

/// The shader's `dither_threshold`: the Bayer value of the direction cell of framebuffer position `pix`'s view ray.
pub fn dither_threshold(pix: [f32; 2], l: &DitherLanes) -> f32 {
    let d: [f32; 3] = std::array::from_fn(|i| l.ray0[i] + pix[0] * l.rayx[i] + pix[1] * l.rayy[i]);
    let c = direction_cell(d, l.sel[2]);
    // (V2-6: moved by the frame's offset under TAAU, wrapped; both partners of a pair read the same value, so they stay complementary)
    let t = bayer8(c[0] as u32 & 7, c[1] as u32 & 7) + l.sel[3];
    t - t.floor()
}

/// The shader's `dither_keep`: whether a fragment of a section drawn in `role` ([`super::cull::ROLE_CHILD`] | [`super::cull::ROLE_FADE`]) keeps its pixel; `scale`
/// the blocks a voxel of the section's **own** level spans (a fade copy weighs with its children's band: half its voxel).
///
/// LOD-FIX-D: `word` is the role word ([`super::cull::pack_role`]): the role bits and the two birth codes. A newcomer ([`super::cull::ROLE_CHILD`], or
/// [`super::cull::ROLE_BIRTH`] where nothing stands in for it) keeps the pixels whose threshold is at least `max(code_c / 15, the band's weight)` (the band's only
/// with [`super::cull::ROLE_CHILD`]), the stand-in ([`super::cull::ROLE_FADE`]) those below `max(code_f / 15, its children's band weight)`.
pub fn dither_keep(word: u32, h: [f32; 2], scale: f32, pix: [f32; 2], l: &DitherLanes, cover: &[f32; 4]) -> bool {
    use super::cull::{ROLE_BIRTH, ROLE_CHILD, ROLE_CODE_C, ROLE_CODE_F, ROLE_FADE};
    if word == 0 {
        return true;
    }
    let role = word & 7;
    if l.sel[2] <= 0.0 {
        return role & ROLE_FADE == 0;
    }
    let t = dither_threshold(pix, l);
    let mut keep = true;
    if role & (ROLE_CHILD | ROLE_BIRTH) != 0 {
        let mut w = ((word >> ROLE_CODE_C) & 15) as f32 * (1.0 / 15.0);
        if role & ROLE_CHILD != 0 {
            w = w.max(dither_weight(h, scale, l, cover));
        }
        keep = t >= w;
    }
    if role & ROLE_FADE != 0 {
        keep = keep && t < (((word >> ROLE_CODE_F) & 15) as f32 * (1.0 / 15.0)).max(dither_weight(h, 0.5 * scale, l, cover));
    }
    keep
}

/// LOD F3 (user 2026-11-26): the shader's `column_keep`, `dither_keep` for a column quad (the DH-style far levels, level >= 3): hard swaps between column levels. A fade copy of
/// level 4 and up (`scale` >= 16 blocks: its children are columns) is never drawn, a child always is; a fade copy of level 3 stands over voxel children and keeps the dither
/// pattern of the Level Blend crossfade (the stand-in's share only: the child's side is a voxel quad).
pub fn column_keep(word: u32, h: [f32; 2], scale: f32, pix: [f32; 2], l: &DitherLanes, cover: &[f32; 4]) -> bool {
    use super::cull::{ROLE_CODE_F, ROLE_FADE};
    if word == 0 || word & 7 & ROLE_FADE == 0 {
        return true;
    }
    if scale >= 16.0 || l.sel[2] <= 0.0 {
        return false;
    }
    dither_threshold(pix, l) < (((word >> ROLE_CODE_F) & 15) as f32 * (1.0 / 15.0)).max(dither_weight(h, 0.5 * scale, l, cover))
}

/// Far-look slice (user 2026-11-18): a voxel of more than this many blocks (level >= 1) draws its block texture once over each voxel face; level 0 keeps the
/// per-block tiling and has no grain at all. The shader's `FAR_SCALE`.
pub const FAR_SCALE: f32 = 1.5;
/// A voxel under [`VAR_PX0`] pixels shows no variation, from [`VAR_PX1`] pixels the full amplitude (a smoothstep between): the shader's `VAR_PX0` / `VAR_PX1`.
pub const VAR_PX0: f32 = 1.0;
pub const VAR_PX1: f32 = 4.0;
/// The darkening a fill quartile of a coarse leaf voxel adds to its opaque far face: the shader's `FAR_LEAF_FILL_DARK`.
pub const FAR_LEAF_FILL_DARK: f32 = 0.05;
/// How far the hole shade of a far leaf face is eased toward 1 (the holes show the bright ground behind): the shader's `FAR_LEAF_HOLE_EASE`.
pub const FAR_LEAF_HOLE_EASE: f32 = 0.5;

/// Whether a voxel of `scale` blocks is on a far level (one stretched texture per face).
pub fn is_far(scale: f32) -> bool {
    scale > FAR_SCALE
}

/// The factor the shader applies to the face's block-unit UV and to its gradients: 1 / voxel size on a far level, 1 at level 0.
pub fn face_uv_scale(scale: f32) -> f32 {
    if is_far(scale) {
        1.0 / scale
    } else {
        1.0
    }
}

/// The shader's `smoothstep`.
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The weight of the far variation of a voxel face: 0 on level 0, else the smoothstep of the voxel's size in pixels (`scale / blocks a pixel spans`).
pub fn variation_weight(scale: f32, blocks_per_pixel: f32) -> f32 {
    if !is_far(scale) {
        return 0.0;
    }
    smoothstep(VAR_PX0, VAR_PX1, scale / blocks_per_pixel.max(1e-6))
}

/// The shader's `far_variation`: the luminance factor of a voxel face, one of 1 + amp * w * (-1, -1/3, 1/3, 1) drawn per voxel (`vox` its world coordinates
/// shifted by `lvl`).
pub fn far_variation(vox: [i32; 3], face: u32, lvl: u32, amp: f32, w: f32) -> f32 {
    let h = hash4(vox, face | 0x400 | (lvl << 12));
    1.0 + amp * w * ((h >> 30) as f32 * (2.0 / 3.0) - 1.0)
}

/// The opaque shade of a far leaf face: the filtered colour times what the holes show (`dark` = frame.cam.w, 1 = none) mixed by the coverage, times the fill darkening.
pub fn far_leaf_shade(dark: f32, coverage: f32, fill_code: u32) -> f32 {
    let dark = dark + (1.0 - dark) * FAR_LEAF_HOLE_EASE;
    (dark + (1.0 - dark) * coverage) * (1.0 - FAR_LEAF_FILL_DARK * fill_code as f32)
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
        // V2-5: the light plane follows the occupancy; its cell index is the occupancy's, four cells to a word
        assert!(s.contains(&format!("const LIGHT_BASE: u32 = {}u;", crate::lod::SIDE_SECTION_WORDS)));
        assert!(s.contains(&format!("const LIGHT_NONE: u32 = {}u;", mc_lod::mesh::LIGHT_UNKNOWN)));
        assert!(s.contains("return (side[base + LIGHT_BASE + (i >> 2u)] >> ((i & 3u) * 8u)) & 255u;"));
        assert!(s.contains("(side[in.side_off] & 2u) == 0u"));
        assert_eq!(crate::lod::SIDE_FLAG_LIGHT, 2);
        assert_eq!(mc_lod::mesh::LIGHT_CELLS % 4, 0, "whole words");
        assert_eq!(crate::lod::SIDE_LIGHT_SECTION_WORDS, crate::lod::SIDE_SECTION_WORDS + (mc_lod::mesh::LIGHT_CELLS / 4) as u32);
    }

    #[test]
    fn the_plants_band_starts_at_the_real_chunks_edge_and_ends_160_blocks_beyond_it() {
        // the camera in the middle of a 16-chunk cover (radius 128): the band is 256 .. 288 blocks from the camera
        let cover = Some([-128, -128, 128, 128]);
        assert_eq!(band(cover, 0.0, 0.0), (128.0 + BAND_FULL, 128.0 + BAND_END));
        // off-centre: the mean of the four sides is still the radius of a square cover
        assert_eq!(band(cover, 40.0, -30.0), (256.0, 288.0));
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

    #[test]
    fn a_thin_far_snow_top_gives_its_white_to_the_sides_and_a_thick_one_keeps_it() {
        // thick tops are untouched: the flat white and no extra on the sides
        for thick in [2.0f32, 3.0, 10.0, 500.0] {
            assert_eq!(snow_thin_weights(thick), (1.0, 0.0), "{thick}");
        }
        // a sub-pixel top keeps little, the sides take over (more of it the thicker the top), the weights are continuous and monotone
        let (keep, side) = snow_thin_weights(SNOW_THIN0);
        assert!((keep - SNOW_THIN_KEEP).abs() < 1e-6 && side > 0.3 && side <= SNOW_THIN_SIDE);
        assert_eq!(snow_thin_weights(0.0), (SNOW_THIN_KEEP, 0.0), "no top at all: no white to hand over");
        let mut prev = snow_thin_weights(0.0).0;
        for i in 1..=130 {
            let (k, s) = snow_thin_weights(i as f32 * 0.01);
            assert!(k >= prev - 1e-6 && (0.0..=SNOW_THIN_SIDE + 1e-6).contains(&s), "{i}");
            prev = k;
        }
        // the shader writes the same constants and the same smoothstep
        let s = shader();
        assert!(s.contains("const SNOW_THIN0: f32 = 0.4;") && s.contains("const SNOW_THIN1: f32 = 2.0;"));
        assert!(s.contains("const SNOW_THIN_KEEP: f32 = 0.15;") && s.contains("const SNOW_THIN_SIDE: f32 = 0.6;"));
        assert!(s.contains("return smoothstep(SNOW_THIN0, SNOW_THIN1, thick);"));
        // a thin bright top (snow, sand) is dimmed, a dark one (grass) or a thick one is not
        assert!(s.contains("const SNOW_THIN_DIM: f32 = 0.4;") && s.contains("const SNOW_BRIGHT0: f32 = 0.65;") && s.contains("const SNOW_BRIGHT1: f32 = 0.9;"));
        assert!((thin_top_dim(0.1, 0.95) - SNOW_THIN_DIM).abs() < 1e-6);
        assert_eq!((thin_top_dim(0.1, 0.4), thin_top_dim(2.0, 0.95)), (1.0, 1.0));
    }

    #[test]
    fn bright_ground_is_never_dimmed_only_leaf_caps_are() {
        let s = shader();
        // the old ground branch is gone: no top of a non-foliage block takes the dim; the dim sits in the leaf cap's branch
        assert!(!s.contains("in.face == 1u && !foliage && in.card == 0u"));
        let cap = s.find("snow_amt = cap;").unwrap();
        let dim = s.find("SNOW_THIN_DIM, (1.0 - snow_thin(thick_quad)) * bright").unwrap();
        assert!(dim > cap && dim - cap < 600, "the dim follows the cap inside the leaf branch");
        // a far desert: voxels of 1 block seen from 10 up at 200 blocks (0.4 px a block): the voxel thickness is under SNOW_THIN0, the merged 16-block quad is not
        let (rel_x, rel_y, px_blocks) = (200.0f32, -10.0f32, 1.0 / 0.4);
        let dist = (rel_x * rel_x + rel_y * rel_y).sqrt();
        let voxel = top_thickness(1.0, rel_y, dist, px_blocks);
        let quad = top_thickness(top_extent_toward(16.0, 16.0, rel_x, 0.0), rel_y, dist, px_blocks);
        assert!(voxel < SNOW_THIN0 && quad > voxel * 10.0);
        // a quad seen along its x axis counts its x extent; a diagonal view counts both
        assert!((top_extent_toward(8.0, 2.0, 100.0, 0.0) - 8.0).abs() < 1e-3);
        assert!((top_extent_toward(8.0, 2.0, 0.0, 100.0) - 2.0).abs() < 1e-3);
        assert!((top_extent_toward(4.0, 4.0, 1.0, 1.0) - 4.0 * 2.0f32.sqrt()).abs() < 1e-3);
        assert!(top_extent_toward(4.0, 4.0, 0.0, 0.0).is_finite());
    }

    #[test]
    fn point_sampling_and_open_leaf_holes_end_at_one_texel_a_pixel() {
        let s = shader();
        assert!(s.contains("const TEXEL_RATE_MAX: f32 = 1.0;"));
        assert!(s.contains("&& !far && rate <= TEXEL_RATE_MAX;") && s.contains("min(frame.look.z, TEXEL_RATE_MAX)"));
        assert!(s.contains("(open_leaf && !is_card && rate > TEXEL_RATE_MAX)"));
        // the match zone no longer point-samples a block that is under 1 px per texel (it did to the plants' band end: 8 texels a pixel at 350 blocks)
        assert!(point_sampled(1.0, 2.0, true, false));
        assert!(!point_sampled(8.0, 2.0, true, false));
        // the tier limit stays for the ground (2 texels), a leaf is capped at 1
        assert!(point_sampled(2.0, 2.0, false, false) && !point_sampled(2.0, 2.0, false, true) && point_sampled(1.0, 2.0, false, true));
        assert!(leaf_holes_open(0.5) && leaf_holes_open(1.0) && !leaf_holes_open(1.01));
    }

    #[test]
    fn the_coarse_card_constants_match_the_mesh_levels() {
        // a tuft of a coarse level: 1.2 blocks across and 1 block high, for the levels the mip keeps plant marks at (1 and 2)
        let s = shader();
        assert!(s.contains("const CARD_COARSE_W: f32 = 1.2;") && s.contains("const CARD_COARSE_H: f32 = 1.0;"));
        assert_eq!(mc_lod::mip::PLANT_MAX_LEVEL, 2);
        // a level-2 voxel is 4 blocks: the tuft takes 0.3 of it, a level-1 voxel (2 blocks) 0.6; never more than 0.9
        for (scale, want) in [(2.0f32, 0.6f32), (4.0, 0.3)] {
            assert!(((1.2f32 / scale).min(0.9) - want).abs() < 1e-6);
        }
    }

    #[test]
    fn a_far_card_sinks_and_flattens_toward_the_ground_tint() {
        let b = (192.0, 224.0);
        // full height and full contrast inside the band, the shrunken card at its end, monotone in between
        assert_eq!((card_height_scale(100.0, b), card_flatten(100.0, b)), (1.0, 0.0));
        assert!((card_height_scale(b.1, b) - CARD_FAR_HEIGHT).abs() < 1e-6);
        assert!((card_flatten(b.1 + 10.0, b) - CARD_FLATTEN).abs() < 1e-6);
        let (mut h, mut f) = (1.0f32, 0.0f32);
        for i in 0..=64 {
            let d = b.0 + (b.1 - b.0) * i as f32 / 64.0;
            let (nh, nf) = (card_height_scale(d, b), card_flatten(d, b));
            assert!(nh <= h + 1e-6 && nf >= f - 1e-6 && nh >= CARD_FAR_HEIGHT - 1e-6 && nf <= CARD_FLATTEN + 1e-6);
            (h, f) = (nh, nf);
        }
        // the fade is the ground tint's own weight: card + tint = 1 everywhere
        for d in [150.0, 192.0, 200.0, 210.0, 224.0, 300.0] {
            assert!((far_fade(d, b) + card_weight(d, b) - 1.0).abs() < 1e-6);
        }
        // Distant Plants off (no band): nothing changes
        assert_eq!((far_fade(500.0, (0.0, 0.0)), card_height_scale(500.0, (0.0, 0.0))), (0.0, 1.0));
        // the shader writes the same
        let s = shader();
        assert!(s.contains("const CARD_FAR_HEIGHT: f32 = 0.4;") && s.contains("const CARD_FLATTEN: f32 = 0.7;"));
        assert!(s.contains("let card_hs = 1.0 - (1.0 - CARD_FAR_HEIGHT) * card_t;"));
        assert!(s.contains("p[1] = y + cv * card_hs + jy;"));
        assert!(s.contains("col = vec4<f32>(mix(col.rgb, avg.rgb, cw * CARD_FLATTEN), col.a);"));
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
    fn the_plants_band_ends_where_the_morph_starts() {
        // 2 px at focal 771: the level-0 morph starts at 431 blocks
        let start = morph_start(2.0 / 771.0) * 2.0 * 771.0 / 2.0;
        // RD 25 (radius 400): the band 464..496 is squeezed to end at the morph's start but keeps the 16 block minimum from the real chunks
        let b = band(Some([-400, -400, 400, 400]), 0.0, 0.0);
        let u = band_under_morph(b, 2.0, 771.0);
        assert!(u.1 >= 416.0 && u.1 <= start.max(416.0) + 1e-3 && u.0 < u.1 && u.0 >= 400.0, "{u:?} {start}");
        // a short render distance is untouched
        let b = band(Some([-160, -160, 160, 160]), 0.0, 0.0);
        assert_eq!(band_under_morph(b, 2.0, 771.0), b);
        // quality 4 at RD 9 (radius 144): ends at the morph's start (215)
        let b = band(Some([-144, -144, 144, 144]), 0.0, 0.0);
        let u = band_under_morph(b, 4.0, 771.0);
        assert!(u.1 < b.1 && u.1 > 144.0 + 15.0 && u.0 < u.1 && u.0 > 144.0, "{u:?}");
        // no plan: unchanged
        assert_eq!(band_under_morph((64.0, 96.0), 0.0, 771.0), (64.0, 96.0));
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
        assert_eq!((mc_lod::morph::MORPH_TOP, mc_lod::morph::MORPH_WALL, mc_lod::mesh::SKIRT_BIOME), (0xF0, 0xE0, 0xF8));
        assert!(s.contains("(mb & 0xFCu) == 0xF0u") && s.contains("(mb & 0xF0u) == 0xE0u") && s.contains("mb < 0xF8u"));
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

#[cfg(test)]
mod dither_tests {
    use super::super::cull::{first_vertex, pack_role, DITHER_START, ROLE_BIRTH, ROLE_BITS, ROLE_CHILD, ROLE_CODE_C, ROLE_CODE_F, ROLE_FADE, ROLE_MASK, SLOT_VERTICES};
    use super::*;

    fn text(name: &str) -> String {
        std::fs::read_to_string(format!("{}/shaders/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap().replace("\r\n", "\n")
    }

    const W: u32 = 320;
    const H: u32 = 180;

    /// A GL perspective, column major.
    fn perspective(fovy_deg: f32, aspect: f32, near: f32, far: f32) -> [f32; 16] {
        let f = 1.0 / (fovy_deg.to_radians() / 2.0).tan();
        let mut m = [0.0f32; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (far + near) / (near - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * near / (near - far);
        m
    }

    /// A camera-relative model-view: roll * pitch * yaw (degrees), column major.
    fn view(yaw: f32, pitch: f32, roll: f32) -> [f32; 16] {
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let (sr, cr) = roll.to_radians().sin_cos();
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let rz = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
        let mul = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| -> [[f32; 3]; 3] { std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum())) };
        let r = mul(rz, mul(rx, ry));
        let mut m = [0.0f32; 16];
        for (row, rr) in r.iter().enumerate() {
            for (col, v) in rr.iter().enumerate() {
                m[col * 4 + row] = *v;
            }
        }
        m[15] = 1.0;
        m
    }

    /// The framebuffer position a camera-relative point lands on (the viewport of the pass: row 0 at the top), `None` behind the eye.
    fn to_pixel(proj: &[f32; 16], mv: &[f32; 16], v: [f32; 3]) -> Option<[f32; 2]> {
        let m = mat_mul(proj, mv);
        let c = mat_apply(&m, [v[0] as f64, v[1] as f64, v[2] as f64, 1.0]);
        (c[3] > 1e-9).then(|| [((c[0] / c[3] + 1.0) * W as f64 / 2.0) as f32, ((1.0 - c[1] / c[3]) * H as f64 / 2.0) as f32])
    }

    fn ray(l: &DitherLanes, pix: [f32; 2]) -> [f32; 3] {
        std::array::from_fn(|i| l.ray0[i] + pix[0] * l.rayx[i] + pix[1] * l.rayy[i])
    }

    fn lanes(yaw: f32, pitch: f32, roll: f32) -> (DitherLanes, [f32; 16], [f32; 16]) {
        let (p, mv) = (perspective(70.0, W as f32 / H as f32, 0.05, 2000.0), view(yaw, pitch, roll));
        (dither_lanes(2.0, 771.0, &p, &mv, [W, H], DITHER_CELL_PX), p, mv)
    }

    #[test]
    fn the_shaders_carry_the_mirrors_constants_and_formulas() {
        let s = text("lod.wgsl");
        assert!(s.contains(&format!("const ROLE_CHILD: u32 = {ROLE_CHILD}u;")) && s.contains(&format!("const ROLE_FADE: u32 = {ROLE_FADE}u;")));
        assert!(s.contains("let ds = 2.0 * scale / frame.dither.x;"));
        assert!(s.contains("let e = ds / max(length(h), 0.001);") && s.contains("let s = clamp((e - 1.0) / (1.0 / frame.dither.y - 1.0), 0.0, 1.0);"));
        assert!(s.contains("let band = 1.0 - s * s * (3.0 - 2.0 * s);"));
        assert!(s.contains("return fract(dither_bayer8(vec2<u32>(bitcast<u32>(c.x) & 7u, bitcast<u32>(c.y) & 7u)) + frame.dither.w);"));
        assert!(s.contains("w = max(w, dither_weight(h, scale));") && s.contains("keep = t >= w;") && s.contains("max(f32((word >> 7u) & 15u) * (1.0 / 15.0), dither_weight(h, 0.5 * scale))"));
        assert!(s.contains("var w = f32((word >> 3u) & 15u) * (1.0 / 15.0);") && s.contains(&format!("const ROLE_BIRTH: u32 = {ROLE_BIRTH}u;")));
        assert_eq!((ROLE_CODE_C, ROLE_CODE_F, ROLE_BITS), (3, 7, 11), "the shader reads the codes at bits 3 and 7 of the 11-bit word");
        assert!(s.contains("let a = vec2<f32>(atan2(d.x, d.z), atan2(d.y, length(d.xz)));"));
        assert!(s.contains("return (f32(v) + 0.5) * (1.0 / 64.0);"));
        assert!(s.contains("let slot = vi >> 14u;") && s.contains("place(vi & 7u, q, origin, scale, sections[h + 13u], (vi >> 3u) & 0x7FFu)"));
        assert_eq!(SLOT_VERTICES, 1 << 14);
        let c = text("lod_cull.wgsl");
        assert!(c.contains(&format!("const ROLE_CHILD: u32 = {ROLE_CHILD}u;")) && c.contains(&format!("const ROLE_FADE: u32 = {ROLE_FADE}u;")));
        assert!(c.contains(&format!("const SLOT_VERTICES: u32 = {SLOT_VERTICES}u;")));
        assert!(c.contains("binof[i] = key | (mask << 10u) | (role << 21u);") && c.contains("cmds[w + 2u] = i * SLOT_VERTICES + role * 8u;"));
        assert!(c.contains("let key = raw & 0x3FFu;") && c.contains("let mask = (raw >> 10u) & 0x7FFu;") && c.contains("let role = raw >> 21u;"));
        assert!(c.contains(&format!("const ROLE_BIRTH: u32 = {ROLE_BIRTH}u;")) && c.contains("return (15u * (fade - age) + fade - 1u) / fade;"));
        assert!(c.contains("return node_far(level, nx, nz) > u.sel.z * f32(1u << level) / u.sel.x && cover_gap(level, nx, nz) > 32.0 * f32(1u << (level - 1u));"));
        // the vertex index of a command: corner in bits 0..2, the role word (role bits and both birth codes) in 3..13, slot above
        for (slot, role, corner) in [(0u32, 0u32, 0u32), (1000, 3, 5), (32767, pack_role(ROLE_FADE | ROLE_CHILD, 15, 15), 2), (7, pack_role(ROLE_BIRTH, 9, 0), 4), (7, ROLE_CHILD, 4)] {
            let v = first_vertex(slot, role) + corner;
            assert_eq!((v >> 14, (v >> 3) & 0x7FF, v & 7), (slot, role, corner));
        }
        assert_eq!(u64::from(first_vertex(32767, ROLE_MASK)) + 5, u64::from(32767u32 * SLOT_VERTICES + ROLE_MASK * 8 + 5), "the largest firstVertex fits a u32");
    }

    #[test]
    fn the_bayer_matrix_has_each_of_its_64_levels_once() {
        let mut v: Vec<f32> = (0..64).map(|i| bayer8(i % 8, i / 8)).collect();
        v.sort_by(f32::total_cmp);
        assert_eq!(v, (0..64).map(|i| (i as f32 + 0.5) / 64.0).collect::<Vec<_>>());
        // so a weight w gives the parent round(w * 64) of every 8 x 8 cells
        for k in 0..=64u32 {
            let w = k as f32 / 64.0;
            assert_eq!((0..64u32).filter(|i| bayer8(i % 8, i / 8) < w).count() as u32, k);
        }
        // and the pattern repeats every 8 cells, also below zero (the shader's bitcast & 7)
        assert_eq!(bayer8((-3i32) as u32 & 7, 2), bayer8(5, 2));
    }

    #[test]
    fn the_ray_basis_inverts_the_pass_projection() {
        let (l, p, mv) = lanes(30.0, -10.0, 3.0);
        assert_eq!(l.sel[1], DITHER_START);
        assert!((l.sel[2] - 2.0 / (p[5] * H as f32)).abs() < 1e-7, "a cell is one pixel at the centre");
        let c = ray(&l, [W as f32 / 2.0, H as f32 / 2.0]);
        assert!(((c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt() - 1.0).abs() < 1e-4);
        for pix in [[0.5f32, 0.5], [160.5, 90.5], [319.5, 10.5], [17.25, 170.75], [250.0, 3.0]] {
            let d = ray(&l, pix);
            let back = to_pixel(&p, &mv, [d[0] * 50.0, d[1] * 50.0, d[2] * 50.0]).expect("in front");
            assert!((back[0] - pix[0]).abs() < 1e-2 && (back[1] - pix[1]).abs() < 1e-2, "{pix:?} -> {back:?}");
        }
        // nothing to draw with: off
        assert_eq!(dither_lanes(2.0, 771.0, &[0.0; 16], &mv, [W, H], 1.0), DitherLanes::OFF);
        assert_eq!(dither_lanes(0.0, 771.0, &p, &mv, [W, H], 1.0), DitherLanes::OFF);
        assert_eq!(dither_lanes(2.0, 771.0, &p, &mv, [0, H], 1.0), DitherLanes::OFF);
    }

    /// The choice that keeps the pattern from crawling: a world direction keeps its threshold whatever way the camera turns, while its pixel moves.
    #[test]
    fn the_pattern_is_fixed_to_world_directions_not_to_the_screen() {
        let (a, pa, ma) = lanes(90.0, 0.0, 0.0);
        let (b, pb, mb) = lanes(97.3, 4.1, 1.5);
        assert_eq!(a.sel[2], b.sel[2]);
        let cell = a.sel[2];
        let c0 = direction_cell(ray(&a, [W as f32 / 2.0, H as f32 / 2.0]), cell);
        assert!(((c0[0] as f32 + 0.5) * cell - std::f32::consts::FRAC_PI_2).abs() < 0.01, "view a looks along +x, far from the azimuth's wrap");
        let (mut checked, mut moved) = (0, 0);
        for k in -40..40 {
            for j in -25..25 {
                let (az, el) = ((c0[0] + k) as f32 * cell + 0.5 * cell, (c0[1] + j) as f32 * cell + 0.5 * cell);
                let v = [el.cos() * az.sin() * 100.0, el.sin() * 100.0, el.cos() * az.cos() * 100.0];
                let (Some(qa), Some(qb)) = (to_pixel(&pa, &ma, v), to_pixel(&pb, &mb, v)) else { continue };
                let inside = |q: [f32; 2]| q[0] >= 0.0 && q[1] >= 0.0 && q[0] < W as f32 && q[1] < H as f32;
                if !inside(qa) || !inside(qb) {
                    continue;
                }
                let want = bayer8((c0[0] + k) as u32 & 7, (c0[1] + j) as u32 & 7);
                assert_eq!(dither_threshold(qa, &a), want, "cell ({k}, {j}) in view a");
                assert_eq!(dither_threshold(qb, &b), want, "cell ({k}, {j}) in view b");
                checked += 1;
                moved += usize::from((qa[0] - qb[0]).abs() + (qa[1] - qb[1]).abs() > 5.0);
            }
        }
        assert!(checked > 500 && moved == checked, "{checked} directions seen by both views, {moved} of them on another pixel");
    }

    #[test]
    fn the_two_levels_split_every_pixel_of_the_band() {
        // (V2-6: also with the TAAU frame's threshold offset: both partners read the same moved threshold)
        for off in [0.0f32, 0.381_966, 0.999] {
            split_every_pixel(off);
        }
    }

    fn split_every_pixel(off: f32) {
        let (mut l, ..) = lanes(30.0, -5.0, 0.0);
        l.sel[3] = off;
        let cover = [0.0f32; 4];
        let sel = l.sel[0];
        let mut fractional = 0;
        for i in 0..4000u32 {
            let pix = [(i * 37 % W) as f32 + 0.5, (i * 11 % H) as f32 + 0.5];
            let s = (1u32 << (i % 4)) as f32;
            let ds = 2.0 * s / sel;
            let r = ds * (0.8 + 0.25 * (i as f32 / 4000.0));
            let a = i as f32 * 0.37;
            let h = [a.cos() * r, a.sin() * r];
            // a child and its fade parent (a voxel twice as big): exactly one keeps the pixel
            let (child, parent) = (dither_keep(ROLE_CHILD, h, s, pix, &l, &cover), dither_keep(ROLE_FADE, h, 2.0 * s, pix, &l, &cover));
            assert!(child != parent, "pixel {pix:?} at {r} blocks, voxel {s}: child {child}, parent {parent}");
            // three levels in a row: the middle one is both
            let n = [
                dither_keep(ROLE_CHILD, h, s, pix, &l, &cover),
                dither_keep(ROLE_CHILD | ROLE_FADE, h, 2.0 * s, pix, &l, &cover),
                dither_keep(ROLE_FADE, h, 4.0 * s, pix, &l, &cover),
            ];
            assert_eq!(n.iter().filter(|&&k| k).count(), 1, "{n:?}");
            // a young group over its stand-in (LOD-FIX-D codes) in the band: still exactly one
            let code = i % 16;
            let (c, f) = (dither_keep(pack_role(ROLE_CHILD, code, 0), h, s, pix, &l, &cover), dither_keep(pack_role(ROLE_FADE, 0, code), h, 2.0 * s, pix, &l, &cover));
            assert!(c != f, "offset {off} code {code}: child {c}, parent {f}");
            let w = dither_weight(h, s, &l, &cover);
            fractional += usize::from(w > 0.0 && w < 1.0);
        }
        assert!(fractional > 1000, "the samples cross the band: {fractional}");
    }

    #[test]
    fn the_band_is_smooth_in_the_parent_error_and_monotone_in_the_distance() {
        let ds = 771.0f32;
        let mut prev = 0.0f32;
        for k in 0..=400 {
            let d = ds * (0.6 + 0.5 * k as f32 / 400.0);
            let w = dither_band(d, ds, DITHER_START);
            assert!((0.0..=1.0).contains(&w) && w >= prev - 1e-6, "monotone in d: {d} {w} after {prev}");
            prev = w;
        }
        assert_eq!(dither_band(ds * DITHER_START * 0.999, ds, DITHER_START), 0.0);
        assert_eq!(dither_band(ds * 1.0001, ds, DITHER_START), 1.0);
        // (no kink: the slope at both ends of the band is near 0)
        // (1 % of the band's depth in from either end: a linear band would be about 0.01 there, the smoothstep about 3e-4)
        let eps = 0.01 * (1.0 - DITHER_START);
        assert!(dither_band(ds * (DITHER_START + eps), ds, DITHER_START) < 1e-3);
        assert!(dither_band(ds * (1.0 - eps), ds, DITHER_START) > 1.0 - 1e-3);
    }

    #[test]
    fn the_frame_offset_moves_the_threshold_and_wraps() {
        let (mut l, ..) = lanes(10.0, -3.0, 0.0);
        for i in 0..500u32 {
            let pix = [(i * 37 % W) as f32 + 0.5, (i * 11 % H) as f32 + 0.5];
            l.sel[3] = 0.0;
            let t0 = dither_threshold(pix, &l);
            l.sel[3] = 0.75;
            let t1 = dither_threshold(pix, &l);
            assert!((0.0..1.0).contains(&t1), "{t1}");
            assert!(((t0 + 0.75).fract() - t1).abs() < 1e-6, "{t0} {t1}");
        }
    }

    #[test]
    fn the_weight_is_0_before_the_band_and_1_wherever_the_parent_is_drawn() {
        let cover = [0.0f32; 4];
        for quality in [1.0f32, 2.0, 4.0] {
            let l = DitherLanes { sel: [quality / 771.0, DITHER_START, 0.001, 0.0], ..lanes(0.0, 0.0, 0.0).0 };
            for level in 0..5u32 {
                let scale = (1u32 << level) as f32;
                let ds = 2.0 * scale / l.sel[0];
                // (the cull accepts the parent where its nearest point is 2^(level + 1) / sel away: the same distance)
                assert!((ds - (1u32 << (level + 1)) as f32 / l.sel[0]).abs() <= ds * 1e-6);
                for k in 0..=90 {
                    let a = (k as f32).to_radians();
                    for r in [1.0001f32, 1.01, 1.5, 3.0] {
                        assert_eq!(dither_weight([a.cos() * ds * r, a.sin() * ds * r], scale, &l, &cover), 1.0, "quality {quality} level {level} r {r}");
                    }
                    for r in [0.0f32, 0.5, DITHER_START * 0.999] {
                        assert_eq!(dither_weight([a.cos() * ds * r, -a.sin() * ds * r], scale, &l, &cover), 0.0, "quality {quality} level {level} r {r}");
                    }
                    // (V2-6: smoothstep in the parent's error e = ds / d: one half at the middle of [1, 1 / start] in e)
                    let rm = 2.0 / (1.0 + 1.0 / DITHER_START);
                    let mid = dither_weight([a.cos() * ds * rm, a.sin() * ds * rm], scale, &l, &cover);
                    assert!((mid - 0.5).abs() < 1e-3, "{mid}");
                }
            }
        }
    }

    #[test]
    fn the_guard_keeps_the_seam_with_the_real_chunks_unchanged() {
        // a quality that puts the level-0 band right at the real chunks: switch at 540 blocks, band from 470
        let mut l = lanes(0.0, 0.0, 0.0).0;
        l.sel[0] = 2.0 / 540.0;
        let cover = [-512.0f32, -512.0, 512.0, 512.0];
        for i in 0..2000u32 {
            let pix = [(i * 13 % W) as f32 + 0.5, (i * 7 % H) as f32 + 0.5];
            // within 16 blocks of the square: the child keeps every pixel, the fade copy none
            let t = i as f32 / 2000.0;
            let h = [512.0 + 16.0 * t, -300.0 + 600.0 * t];
            assert!(dither_keep(ROLE_CHILD, h, 1.0, pix, &l, &cover) && !dither_keep(ROLE_FADE, h, 2.0, pix, &l, &cover), "{h:?}");
        }
        let w = dither_weight([532.0, 0.0], 1.0, &l, &cover);
        assert!(w > 0.0 && w < 0.5, "the guard ramps from 16 to 32 blocks: {w}");
    }

    #[test]
    fn column_levels_swap_hard_and_the_voxel_border_keeps_the_crossfade() {
        let mut l = lanes(0.0, 0.0, 0.0).0;
        l.sel[0] = 2.0 / 540.0;
        let cover = [-512.0f32, -512.0, 512.0, 512.0];
        for i in 0..2000u32 {
            let pix = [(i * 13 % W) as f32 + 0.5, (i * 7 % H) as f32 + 0.5];
            let h = [300.0 + 0.1 * i as f32, -200.0 + 0.3 * i as f32];
            // a child of a column level is always drawn, in any band; a fade copy of level 4 and up (its children are columns) never
            assert!(column_keep(ROLE_CHILD, h, 8.0, pix, &l, &cover) && column_keep(ROLE_CHILD, h, 16.0, pix, &l, &cover));
            assert!(!column_keep(ROLE_FADE, h, 16.0, pix, &l, &cover) && !column_keep(ROLE_CHILD | ROLE_FADE, h, 32.0, pix, &l, &cover));
            assert!(column_keep(0, h, 32.0, pix, &l, &cover));
            // level 3 over voxel children: the stand-in's share is the voxel quad's (the same pattern as `dither_keep`)
            assert_eq!(column_keep(ROLE_FADE, h, 8.0, pix, &l, &cover), dither_keep(ROLE_FADE, h, 8.0, pix, &l, &cover));
        }
        let o = DitherLanes::OFF;
        assert!(!column_keep(ROLE_FADE, [600.0, 0.0], 8.0, [1.5, 2.5], &o, &[0.0; 4]) && column_keep(ROLE_CHILD, [600.0, 0.0], 8.0, [1.5, 2.5], &o, &[0.0; 4]));
    }

    #[test]
    fn without_lanes_the_switch_stays_hard() {
        let o = DitherLanes::OFF;
        let (h, pix, c) = ([600.0f32, 0.0], [10.5f32, 3.5], [0.0f32; 4]);
        assert!(dither_keep(0, h, 1.0, pix, &o, &c));
        assert!(dither_keep(ROLE_CHILD, h, 1.0, pix, &o, &c));
        assert!(!dither_keep(ROLE_FADE, h, 2.0, pix, &o, &c));
        assert!(!dither_keep(ROLE_CHILD | ROLE_FADE, h, 2.0, pix, &o, &c));
        assert_eq!(dither_weight(h, 1.0, &o, &c), 0.0);
    }

    #[test]
    fn the_variable_sets_the_cell_or_switches_the_dither_off() {
        assert_eq!(dither_cell_of(None), Some(DITHER_CELL_PX));
        assert_eq!(dither_cell_of(Some("0")), None);
        assert_eq!(dither_cell_of(Some("-1")), None);
        assert_eq!(dither_cell_of(Some("2")), Some(2.0));
        assert_eq!(dither_cell_of(Some(" 1.5 ")), Some(1.5));
        assert_eq!(dither_cell_of(Some("on")), Some(DITHER_CELL_PX));
    }
}

#[cfg(test)]
mod far_tests {
    use super::*;

    fn shader() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/lod.wgsl")).unwrap().replace("\r\n", "\n")
    }

    #[test]
    fn the_far_constants_are_the_shaders() {
        let s = shader();
        assert!(s.contains(&format!("const FAR_SCALE: f32 = {FAR_SCALE:?};")));
        assert!(s.contains(&format!("const VAR_PX0: f32 = {VAR_PX0:?};")) && s.contains(&format!("const VAR_PX1: f32 = {VAR_PX1:?};")));
        assert!(s.contains(&format!("const FAR_LEAF_FILL_DARK: f32 = {FAR_LEAF_FILL_DARK:?};")));
        assert!(s.contains(&format!("const FAR_LEAF_HOLE_EASE: f32 = {FAR_LEAF_HOLE_EASE:?};")));
        // the noise grain is gone from the shader, whatever the level
        assert!(!s.contains("noise_delta") && !s.contains("NOISE_P0") && !s.contains("NOISE_CELL_PX"));
        // the variation is gated by the far test and drawn per voxel (the world block shifted by the level)
        assert!(s.contains("in.qd.z > FAR_SCALE && frame.look.y > 0.0"));
        assert!(s.contains("world_block(in) >> vec3<u32>(lvl)") && s.contains("face | 0x400u | (lvl << 12u)"));
        assert!(s.contains("let vs = select(1.0, 1.0 / in.qd.z, far);"));
        assert_eq!(crate::lod::tiles::VARIATION, 0.05);
    }

    #[test]
    fn a_far_face_stretches_its_texture_once_over_the_voxel_and_level_0_keeps_the_block_tiling() {
        // an 8-block voxel (level 3): a quad of 2 x 1 voxels is 16 x 8 blocks; its far corner reads the tile at (2, 1): the tile repeats once per VOXEL
        let s = face_uv_scale(8.0);
        assert_eq!(s, 0.125);
        assert_eq!([16.0 * s, 8.0 * s], [2.0, 1.0]);
        // a voxel's own edge is one tile
        assert_eq!(8.0 * s, 1.0);
        // the gradients scale with it, so the mip matches the screen size: a pixel of 4 blocks is 0.5 tile
        assert_eq!(4.0 * s, 0.5);
        // level 1 (2 blocks) likewise
        assert_eq!(face_uv_scale(2.0), 0.5);
        // level 0 (and a plant card, scale 1): world blocks, one tile a block, unchanged
        assert_eq!(face_uv_scale(1.0), 1.0);
        assert!(!is_far(1.0) && is_far(2.0) && is_far(16.0));
    }

    #[test]
    fn the_variation_is_off_on_level_0_whatever_the_distance() {
        for bpp in [0.001, 0.05, 0.5, 4.0] {
            assert_eq!(variation_weight(1.0, bpp), 0.0);
        }
        // (and with the amplitude at zero it is the identity on every level)
        assert_eq!(far_variation([3, 4, 5], 1, 2, 0.0, 1.0), 1.0);
        assert_eq!(far_variation([3, 4, 5], 1, 2, 0.05, 0.0), 1.0);
    }

    #[test]
    fn the_variation_has_four_steps_within_5_percent_and_fades_with_the_voxel_size() {
        let mut seen = std::collections::BTreeSet::new();
        let mut sum = 0.0f64;
        let n = 4096;
        for i in 0..n {
            let v = far_variation([i % 64 - 20, i / 64, i * 7 - 300], (i % 6) as u32, 1 + (i % 3) as u32, 0.05, 1.0);
            assert!((0.95 - 1e-6..=1.05 + 1e-6).contains(&v), "{v}");
            seen.insert((v * 10000.0).round() as i32);
            sum += f64::from(v);
        }
        assert_eq!(seen.len(), 4, "{seen:?}");
        assert!((sum / f64::from(n) - 1.0).abs() < 0.003, "the mean stays put: {}", sum / f64::from(n));
        // deterministic: the same voxel and face have the same factor every frame
        assert_eq!(far_variation([9, -3, 1], 2, 3, 0.05, 1.0), far_variation([9, -3, 1], 2, 3, 0.05, 1.0));
        // a voxel under 1 pixel: nothing; from 4 pixels: full; monotone between
        assert_eq!(variation_weight(2.0, 4.0), 0.0);
        assert_eq!(variation_weight(8.0, 1.0), 1.0);
        let mut last = 0.0;
        for i in 1..=64 {
            let w = variation_weight(4.0, 4.0 / (i as f32 * 0.1));
            assert!(w >= last - 1e-6);
            last = w;
        }
    }

    #[test]
    fn the_haze_ramp_starts_at_zero_rises_monotonically_and_off_is_zero() {
        assert_eq!(haze_amount(0.0, 800.0, HAZE_STRENGTH), 0.0);
        assert_eq!(haze_amount(-50.0, 800.0, HAZE_STRENGTH), 0.0, "inside the real chunks");
        let mut last = 0.0;
        for i in 0..=1000 {
            let h = haze_amount(i as f32, 800.0, HAZE_STRENGTH);
            assert!(h >= last, "monotonic at {i}");
            assert!((0.0..=HAZE_STRENGTH).contains(&h));
            last = h;
        }
        assert!((haze_amount(800.0, 800.0, HAZE_STRENGTH) - HAZE_STRENGTH).abs() < 1e-6 && haze_amount(5000.0, 800.0, HAZE_STRENGTH) == HAZE_STRENGTH, "capped at the end");
        assert!((haze_amount(400.0, 800.0, HAZE_STRENGTH) - 0.2).abs() < 1e-6, "about 20 % halfway");
        assert_eq!(haze_amount(300.0, 800.0, 0.0), 0.0, "strength 0 = off");
        assert!(haze_amount(10.0, 0.0, HAZE_STRENGTH).is_finite(), "a zero span does not divide by zero");
        // the shader carries the same formula and only acts on a non-zero lane
        let s = shader();
        assert!(s.contains("return frame.ray0.w * t * t;") && s.contains("if (frame.ray0.w > 0.0 &&"));
    }

    #[test]
    fn a_far_leaf_face_is_opaque_and_darker_for_a_sparser_voxel() {
        // full coverage: no shade from the holes; a quartile of fill takes 5 % each
        assert!((far_leaf_shade(0.6, 1.0, 0) - 1.0).abs() < 1e-6);
        assert!((far_leaf_shade(0.6, 1.0, 3) - 0.85).abs() < 1e-6);
        // no coverage: the shade of what the holes show, eased halfway to 1
        assert!((far_leaf_shade(0.6, 0.0, 0) - 0.8).abs() < 1e-6);
        // the far leaf path cuts nothing: it sets alpha to 1 and never reaches the hashed threshold
        let s = shader();
        let a = s.find("if (opaque_leaf) {").expect("far leaf branch");
        let b = s.find("} else if (foliage) {").expect("level 0 branch");
        assert!(a < b && !s[a..b].contains("discard") && !s[a..b].contains("hashed_threshold"));
    }
}
