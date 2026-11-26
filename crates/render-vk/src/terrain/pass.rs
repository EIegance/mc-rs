//! What one terrain pass needs from the GL state the game set up (the matrices, the fog, the lightmap) and the matrix maths that turns
//! it into Vulkan's clip space: reverse-Z depth (D3) and a flipped y, so the picture is the GL one.
//!
//! Matrices are GL's: column major, `m[col * 4 + row]`.

/// `glFogi(GL_FOG_MODE, ..)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FogMode {
    Off,
    Linear,
    Exp,
    Exp2,
    /// VK-FOG (not vanilla): linear from 0 to `end`, the amount from the custom curve (`fog_curve`) at distance / end.
    Curve,
}

impl FogMode {
    pub fn code(self) -> f32 {
        match self {
            FogMode::Off => 0.0,
            FogMode::Linear => 1.0,
            FogMode::Exp => 2.0,
            FogMode::Exp2 => 3.0,
            FogMode::Curve => 4.0,
        }
    }
}

/// The fixed-function fog: `Linear` is `(end - c) / (end - start)`, `Exp` is `e^(-density * c)`, `Exp2` is `e^(-(density * c)^2)`, all
/// clamped to 0..1, where `c` is the eye-space depth `|z|` (or the distance from the eye with `radial`, `GL_NV_fog_distance`'s
/// `GL_EYE_RADIAL_NV`, which the original asks for where the driver has it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub mode: FogMode,
    pub start: f32,
    pub end: f32,
    pub density: f32,
    pub color: [f32; 3],
    pub radial: bool,
}

impl Fog {
    /// The factor of the unfogged colour (`f` of the GL specification), for the tests and the CPU side.
    pub fn factor(&self, c: f32) -> f32 {
        let f = match self.mode {
            FogMode::Off => 1.0,
            FogMode::Linear => (self.end - c) / (self.end - self.start),
            FogMode::Exp => (-self.density * c).exp(),
            FogMode::Exp2 => (-(self.density * c) * (self.density * c)).exp(),
            FogMode::Curve => crate::fog_curve::current().factor(c / self.end),
        };
        f.clamp(0.0, 1.0)
    }
}

/// The state of one pass.
#[derive(Debug, Clone)]
pub struct PassParams {
    /// 0 opaque and cut-out (blend off, back faces culled), 1 translucent (blend on, no culling).
    pub layer: usize,
    /// Colour writes off, depth only (the first translucent pass of fancy graphics).
    pub depth_only: bool,
    /// The camera the sections are drawn relative to (`prevX + (x - prevX) * tickDelta`).
    pub cam: (f64, f64, f64),
    /// The GL projection and model-view matrices of the world camera.
    pub proj: [f32; 16],
    pub model_view: [f32; 16],
    pub fog: Fog,
    /// The alpha test reference (`glAlphaFunc(GL_GREATER, ref)`): a fragment passes when its alpha is above it.
    pub alpha_ref: f32,
    /// The lightmap, 16 x 16 ARGB, row = sky light, column = block light.
    pub lightmap: [u32; 256],
}

fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut r = [0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            r[col * 4 + row] = (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum();
        }
    }
    r
}

/// The projection with its clip z mapped for reverse-Z depth: `z' = (w - z) / 2`, so the near plane is 1 and the far plane 0
/// (`ndc_vk = (1 - ndc_gl) / 2`). It is a row operation, so it is exact in `f64`.
pub fn reverse_z(proj: &[f32; 16]) -> [f64; 16] {
    let mut p = proj.map(f64::from);
    for col in 0..4 {
        p[col * 4 + 2] = (p[col * 4 + 3] - p[col * 4 + 2]) / 2.0;
    }
    p
}

/// `projection * model-view` in clip space of the Vulkan pipelines: reverse-Z depth. (The y flip is the viewport's: a negative height.)
pub fn clip_matrix(proj: &[f32; 16], model_view: &[f32; 16]) -> [f32; 16] {
    mul(&reverse_z(proj), &model_view.map(f64::from)).map(|v| v as f32)
}

/// `projection * model-view` with GL's clip z (the clip volume is `-w <= x, y, z <= w`): the frustum the CPU culls against (the reverse-Z
/// matrix of [`clip_matrix`] has the same volume).
pub fn gl_clip(proj: &[f32; 16], model_view: &[f32; 16]) -> [f64; 16] {
    mul(&proj.map(f64::from), &model_view.map(f64::from))
}

/// Where the eye is, in the space the model-view matrix is applied to (the camera-relative space of the terrain pass): the point the
/// model-view maps to the eye-space origin. `None` when the matrix does not map rigidly-handed (singular, or a mirror: the facing test
/// would flip).
pub fn eye_position(model_view: &[f32; 16]) -> Option<[f64; 3]> {
    let m = model_view.map(f64::from);
    // rows of the 3x3 part and the translation
    let r = [[m[0], m[4], m[8]], [m[1], m[5], m[9]], [m[2], m[6], m[10]]];
    let t = [m[12], m[13], m[14]];
    let det = r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1]) - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0]);
    if det.partial_cmp(&1e-12) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    // Cramer's rule for R e = -t
    let b = [-t[0], -t[1], -t[2]];
    let col = |c: usize| {
        let mut x = r;
        for row in 0..3 {
            x[row][c] = b[row];
        }
        x[0][0] * (x[1][1] * x[2][2] - x[1][2] * x[2][1]) - x[0][1] * (x[1][0] * x[2][2] - x[1][2] * x[2][0]) + x[0][2] * (x[1][0] * x[2][1] - x[1][1] * x[2][0])
    };
    let e = [col(0) / det, col(1) / det, col(2) / det];
    e.iter().all(|v| v.is_finite()).then_some(e)
}

/// The first three rows of the model-view matrix (row `r` is `m[r], m[4 + r], m[8 + r], m[12 + r]`): the eye-space position of a point
/// is the dot product of each with `(x, y, z, 1)`.
pub fn eye_rows(model_view: &[f32; 16]) -> [[f32; 4]; 3] {
    [0, 1, 2].map(|r| [model_view[r], model_view[4 + r], model_view[8 + r], model_view[12 + r]])
}

/// The camera split into the integer part (blocks, exact) and the fraction, so that `section origin - cam` is computed as an exact
/// integer difference minus a small fraction.
pub fn split_camera(cam: (f64, f64, f64)) -> ([i32; 3], [f32; 3]) {
    let f = [cam.0.floor(), cam.1.floor(), cam.2.floor()];
    // (as saturates; a camera beyond i32 is outside the world)
    ([f[0] as i32, f[1] as i32, f[2] as i32], [(cam.0 - f[0]) as f32, (cam.1 - f[1]) as f32, (cam.2 - f[2]) as f32])
}

/// The bytes of the pass uniform block of `terrain.wgsl` (std140: 7 vec4 + a mat4 = 192 bytes, then the fog curve's 8 vec4, then the big sprites'
/// [`MAX_BIG_TILES`] vec4, then the anti-aliasing vec4, then the render-origin block, then the dynamic lights' count and the lights).
pub const UNIFORM_SIZE: usize = UNIFORM_OFF_ATMOS + crate::atmos::BYTES;
/// Where the atmosphere block is (`atm`, the biome atmosphere's Full fog, 8 vec4, the last of the block; ATM-4): zeros = off, the shader does exactly what it did before.
pub const UNIFORM_OFF_ATMOS: usize = UNIFORM_OFF_SEAM + 16;
/// Where the LOD seam lane is (`seam`, a vec4, the last of the block): the outer edge of the real terrain in blocks, `[min x, min z, max x, max z]`; zeros = none.
pub const UNIFORM_OFF_SEAM: usize = UNIFORM_OFF_DYN_CONES + super::dynlight::MAX_LIGHTS * 16;
/// Where the anti-aliasing lanes are (F2): `x` = 1 when the pass draws into multisampled targets and its cut-out fragments output
/// alpha-to-coverage instead of discarding (`uniform_bytes` leaves it 0: the alpha test discards, as always).
pub const UNIFORM_OFF_AA: usize = UNIFORM_OFF_BIG + MAX_BIG_TILES * 16;
/// Where the dynamic lights' block starts (GFXFIX-3): `dyn_count` (a uvec4, the count in x), then the [`super::dynlight::MAX_LIGHTS`] vec4 lights.
pub const UNIFORM_OFF_DYN: usize = UNIFORM_OFF_GROUPS + GROUP_CELLS * GROUP_CELLS * 16;
/// Where the dynamic lights themselves start.
pub const UNIFORM_OFF_DYN_LIGHTS: usize = UNIFORM_OFF_DYN + 16;
/// Where the lights' cones start (LIGHT-HELMET): per light a vec4, the unit axis in xyz and the reach in w (0: a point light).
pub const UNIFORM_OFF_DYN_CONES: usize = UNIFORM_OFF_DYN_LIGHTS + super::dynlight::MAX_LIGHTS * 16;
/// Where the render-origin block starts: `grp` (ivec4: the block x and z of the lowest of the [`GROUP_CELLS`] x [`GROUP_CELLS`] render origins, 0, 0), then
/// per render origin (x fastest, then z) a vec4 with the translation `t1` of `model-view * T(origin - camera)`.
pub const UNIFORM_OFF_GRP: usize = UNIFORM_OFF_AA + 16;
/// Where the `t1` vectors start.
pub const UNIFORM_OFF_GROUPS: usize = UNIFORM_OFF_GRP + 16;
/// The render origins (`ChunkRenderer` groups: blocks with the low 10 bits cleared) per axis that the block covers, around the camera's own:
/// 5 reaches 1024 blocks from the camera (a section farther out takes the shader's own sum).
pub const GROUP_CELLS: usize = 5;
/// Where the fog curve's points start in the block.
pub const UNIFORM_OFF_CURVE: usize = 192;
/// Where the rectangles of the sprites bigger than the atlas' tile start: `(x, y, edge, 0)` each, in texels; an edge of 0 is an unused entry.
pub const UNIFORM_OFF_BIG: usize = UNIFORM_OFF_CURVE + crate::fog_curve::PACKED_BYTES;
/// The most sprites bigger than the tile (vanilla has two: `water_flow` and `lava_flow`, 32 x 32); with more the shader does not clamp.
pub const MAX_BIG_TILES: usize = 8;
/// Where the atlas mip lanes are: `misc.z` (the tile edge in texels, 0 = no clamp) and `misc.w` (the atlas image's mip levels, 0 = the atlas
/// has none and the shader samples level 0 as before). `uniform_bytes` leaves both 0.
pub const UNIFORM_OFF_MIP: usize = 184;

/// Where the shader's most anisotropic taps go: `cam_frac.w` (1 or less = no anisotropic filtering, as the lane is 0 in a block of a plain atlas).
pub const UNIFORM_OFF_ANISOTROPY: usize = 140;

/// Writes the atlas mip lanes of a pass block made by [`uniform_bytes`] (F5): the tile edge, the levels the image has, the most anisotropic taps and the
/// big sprites' rectangles.
pub fn set_mip_lanes(block: &mut [u8], tiles: &AtlasTiles, levels: u32, anisotropy: f32) {
    block[UNIFORM_OFF_ANISOTROPY..UNIFORM_OFF_ANISOTROPY + 4].copy_from_slice(&anisotropy.to_le_bytes());
    block[UNIFORM_OFF_MIP..UNIFORM_OFF_MIP + 4].copy_from_slice(&(tiles.tile as f32).to_le_bytes());
    block[UNIFORM_OFF_MIP + 4..UNIFORM_OFF_MIP + 8].copy_from_slice(&(levels as f32).to_le_bytes());
    for (i, r) in tiles.big.iter().take(MAX_BIG_TILES).enumerate() {
        for (j, v) in [r[0] as f32, r[1] as f32, r[2] as f32, 0.0].iter().enumerate() {
            let at = UNIFORM_OFF_BIG + i * 16 + j * 4;
            block[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// Writes the dynamic lights of the frame into a pass block made by [`uniform_bytes`] (GFXFIX-3): their count and their positions relative to the pass' camera.
/// No lights leave the block zero, which is the shader's "none".
pub fn set_dyn_lights(block: &mut [u8], lights: &super::dynlight::DynLights, cam: (f64, f64, f64)) {
    if lights.is_empty() {
        return;
    }
    block[UNIFORM_OFF_DYN..UNIFORM_OFF_DYN + 4].copy_from_slice(&(lights.len() as u32).to_le_bytes());
    // (`dyn_count.w`: the strength curve word, 0 = the lines `level - distance`)
    block[UNIFORM_OFF_DYN + 12..UNIFORM_OFF_DYN + 16].copy_from_slice(&lights.curve().to_le_bytes());
    for (i, l) in lights.pack(cam).iter().take(lights.len()).enumerate() {
        for (k, v) in l.iter().enumerate() {
            let at = UNIFORM_OFF_DYN_LIGHTS + i * 16 + k * 4;
            block[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    if lights.has_cones() {
        for (i, c) in lights.pack_cones().iter().take(lights.len()).enumerate() {
            for (k, v) in c.iter().enumerate() {
                let at = UNIFORM_OFF_DYN_CONES + i * 16 + k * 4;
                block[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

/// SHINE: the glow lanes of the pass block, `dyn_count.y` (the glow in per cent, 0 = off: the shader leaves the lightmap alone and does not read the mask) and
/// `dyn_count.z` (the emissive mask's levels, at least 1). `dyn_count.x` stays the dynamic lights' count.
pub fn set_glow_lanes(block: &mut [u8], percent: u8, mask_levels: u32) {
    if percent == 0 {
        return;
    }
    block[UNIFORM_OFF_DYN + 4..UNIFORM_OFF_DYN + 8].copy_from_slice(&u32::from(percent.min(100)).to_le_bytes());
    block[UNIFORM_OFF_DYN + 8..UNIFORM_OFF_DYN + 12].copy_from_slice(&mask_levels.max(1).to_le_bytes());
}

/// HDR: the lift lanes of the pass block, `grp.w` (the gain in 1/1000, 0 = off: the shader leaves the colour alone and does not read the mask) and
/// `dyn_count.z` (the emissive mask's levels, at least 1; the glow writes the same value).
pub fn set_hdr_lanes(block: &mut [u8], permille: u16, mask_levels: u32) {
    if permille == 0 {
        return;
    }
    block[UNIFORM_OFF_GRP + 12..UNIFORM_OFF_GRP + 16].copy_from_slice(&i32::from(permille).to_le_bytes());
    block[UNIFORM_OFF_DYN + 8..UNIFORM_OFF_DYN + 12].copy_from_slice(&mask_levels.max(1).to_le_bytes());
}

/// Where the fade lanes are (FADE-IN): `aa.y` (the fade time in seconds, 0 = off), `aa.z` (the terrain clock now) and `aa.w` (1 for the blended
/// translucent colour pass, whose alpha is scaled by the fade; 0 for the passes whose fragments are dithered away).
pub const UNIFORM_OFF_FADE: usize = UNIFORM_OFF_AA + 4;

/// Writes the fade lanes of a pass block made by [`uniform_bytes`] (FADE-IN, `chunk_fade_in`, not vanilla). `seconds` 0 leaves the block as it was: the
/// shader then does exactly what it did before the feature.
pub fn set_fade_lanes(block: &mut [u8], seconds: f32, now: f32, blended: bool) {
    if seconds <= 0.0 {
        return;
    }
    for (i, v) in [seconds, now, if blended { 1.0 } else { 0.0 }].iter().enumerate() {
        block[UNIFORM_OFF_FADE + i * 4..UNIFORM_OFF_FADE + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// LOD seam (slice 4): the light of the last real chunk ramps toward the distant terrain's flat light over this many blocks (`SEAM_RAMP_BLOCKS` of `parts/seam.wgsl`).
pub const SEAM_RAMP_BLOCKS: f32 = 16.0;

/// The ramp's weight at `d` blocks inside the real terrain's outer edge (`seam_weight` of `parts/seam.wgsl`): 1 at the edge, 0 from [`SEAM_RAMP_BLOCKS`] in.
pub fn seam_weight(d: f32) -> f32 {
    (1.0 - d / SEAM_RAMP_BLOCKS).clamp(0.0, 1.0)
}

/// Blocks from (x, z) to the outer edge of the real rectangle `[min x, min z, max x, max z]`, inward (what the vertex shader measures).
pub fn seam_distance(rect: [f32; 4], x: f32, z: f32) -> f32 {
    (x - rect[0]).min(rect[2] - x).min((z - rect[1]).min(rect[3] - z))
}

/// The light the lightmap is read at (`seam_light` of `terrain.wgsl`): the vertex's smooth light mixed to the flat one by the weight.
pub fn seam_light(smooth: [f32; 2], flat: [f32; 2], w: f32) -> [f32; 2] {
    if w > 0.0 {
        [smooth[0] + (flat[0] - smooth[0]) * w, smooth[1] + (flat[1] - smooth[1]) * w]
    } else {
        smooth
    }
}

/// The colour formula the exact and the distant renderer share (`water_rgba` of `parts/seam.wgsl`): `texel * tint * shade * lm`, the alpha `texel * alpha_k * lm.a`.
pub fn water_rgba(texel: [f32; 4], tint: [f32; 3], shade: f32, lm: [f32; 4], alpha_k: f32) -> [f32; 4] {
    [texel[0] * tint[0] * shade * lm[0], texel[1] * tint[1] * shade * lm[1], texel[2] * tint[2] * shade * lm[2], texel[3] * alpha_k * lm[3]]
}

/// Writes the frame's atmosphere block (`crate::atmos::current`) into a pass block made by [`uniform_bytes`]; with none set the lane stays the zeros the shader skips on.
pub fn set_atmos_lane(block: &mut [u8]) {
    crate::atmos::put_current(block, UNIFORM_OFF_ATMOS);
}

/// Writes the seam lane of a pass block made by [`uniform_bytes`]; `None` leaves the zeros (no distant terrain: the shader does exactly what it did before).
pub fn set_seam_lane(block: &mut [u8], rect: Option<[f32; 4]>) {
    let Some(r) = rect else { return };
    for (i, v) in r.iter().enumerate() {
        block[UNIFORM_OFF_SEAM + i * 4..UNIFORM_OFF_SEAM + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// The weight of the distant water under the real water, `d` blocks inside the real terrain's edge (`seam_water_weight` of `parts/seam.wgsl`): 1 at the edge, 0 from
/// [`SEAM_WATER_BAND`] in.
pub fn seam_water_weight(d: f32) -> f32 {
    let t = (d / SEAM_WATER_BAND).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The real water's alpha that leaves one layer of water over the distant water's `a * w` (`seam_real_alpha` of `parts/seam.wgsl`): `(1 - a w) (1 - result) = 1 - a`.
pub fn seam_real_alpha(a: f32, w: f32) -> f32 {
    a * (1.0 - w) / (1.0 - a * w).max(1.0e-4)
}

/// The width in blocks of the water's complementary alpha ramp (`SEAM_WATER_BAND` of `parts/seam.wgsl`, LOD-SEAM-WATER).
pub const SEAM_WATER_BAND: f32 = 8.0;

/// Marks the translucent colour pass of a block made by [`uniform_bytes`] as the one that lets its water's alpha ramp out over the last [`SEAM_WATER_BAND`] blocks beside
/// distant terrain (`aa.x` = -1; the opaque / cut-out layer keeps its multisample count there, the depth-only pass its 0).
pub fn set_water_seam(block: &mut [u8]) {
    block[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].copy_from_slice(&(-1.0f32).to_le_bytes());
}

/// The clock lane that holds every section at a fixed progress (`Terrain::set_fade_hold`, a hook for screenshots): `-1 - progress`, which no real clock is.
pub fn hold_clock(progress: f32) -> f32 {
    -1.0 - progress.clamp(0.0, 1.0)
}

/// The fade of a section as the shader computes it: 0 = see-through, 1 = opaque (a smoothstep of the seconds since `first_drawn`
/// over `seconds`; no fade, `seconds` 0, is 1).
pub fn fade_amount(now: f32, first_drawn: f32, seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }
    let p = ((now - first_drawn) / seconds).clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// Where the layer of the pass goes in the block (SOD-5): `grp.z`, which the palette vertex shader reads to pick the section's palette of that layer.
pub const UNIFORM_OFF_LAYER: usize = UNIFORM_OFF_GRP + 8;

/// Writes the pass' layer into a block made by [`uniform_bytes`] (the palette vertex's `vs_pal` picks the palette of that layer).
pub fn set_layer_lane(block: &mut [u8], layer: usize) {
    block[UNIFORM_OFF_LAYER..UNIFORM_OFF_LAYER + 4].copy_from_slice(&(layer as i32).to_le_bytes());
}

/// Turns on the per-sample alpha test of a pass block made by [`uniform_bytes`] (F2): for the opaque / cut-out layer drawn into a multisampled world
/// of `samples` samples (the shader's `fs_ms` reads the count from the lane).
pub fn set_a2c(block: &mut [u8], samples: u8) {
    block[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].copy_from_slice(&f32::from(samples).to_le_bytes());
}

/// How the atlas is cut into tiles, for the shader that keeps a minified lookup inside its tile (F5). The default clamps nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AtlasTiles {
    /// The edge of the base tile in texels, on a grid from the atlas' origin; 0 = no clamp.
    pub tile: u32,
    /// Sprites bigger than the tile: `[x, y, edge]` (at most [`MAX_BIG_TILES`]; the client leaves `tile` 0 when there are more).
    pub big: Vec<[u32; 3]>,
}

/// The bytes of the pass uniform block; the fog curve's points are [`crate::fog_curve::current`] when the fog mode is the curve.
pub fn uniform_bytes(p: &PassParams) -> [u8; UNIFORM_SIZE] {
    uniform_bytes_for(p, false)
}

/// [`uniform_bytes`], for the seam-exact vertex path when `watertight` (see [`uniform_bytes_mode`]).
pub fn uniform_bytes_for(p: &PassParams, watertight: bool) -> [u8; UNIFORM_SIZE] {
    let curve = if p.fog.mode == FogMode::Curve { crate::fog_curve::current() } else { crate::fog_curve::Curve::default() };
    uniform_bytes_mode(p, &curve, watertight)
}

/// [`uniform_bytes`] with the fog curve given (written only when the fog mode is the curve; the block is zero there otherwise).
pub fn uniform_bytes_with(p: &PassParams, curve: &crate::fog_curve::Curve) -> [u8; UNIFORM_SIZE] {
    uniform_bytes_mode(p, curve, false)
}

/// [`uniform_bytes_with`], and with `watertight` the block of the seam-exact vertex path (`vk_watertight_seams`, not vanilla): the combined
/// projection * model-view, and the mode flag 2 (the shader then places a vertex from its absolute position alone, see `vs_main`).
pub fn uniform_bytes_mode(p: &PassParams, curve: &crate::fog_curve::Curve, watertight: bool) -> [u8; UNIFORM_SIZE] {
    let mut out = [0u8; UNIFORM_SIZE];
    if p.fog.mode == FogMode::Curve {
        out[UNIFORM_OFF_CURVE..UNIFORM_OFF_BIG].copy_from_slice(&curve.pack_bytes());
    }
    let mut put = |at: usize, vals: &[f32]| {
        for (i, v) in vals.iter().enumerate() {
            out[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    // the vanilla chain of matrices (see `chain_groups`) needs an affine model-view; the combined matrix below is the fallback
    let groups = if watertight { None } else { chain_groups(p) };
    match &groups {
        Some(_) => put(0, &p.proj),
        None => put(0, &clip_matrix(&p.proj, &p.model_view)),
    }
    let rows = eye_rows(&p.model_view);
    put(64, &rows[0]);
    put(80, &rows[1]);
    put(96, &rows[2]);
    let (ci, cf) = split_camera(p.cam);
    // cam_floor: ivec4 (xyz, 0)
    for (i, v) in ci.iter().enumerate() {
        out[112 + i * 4..112 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let mut put = |at: usize, vals: &[f32]| {
        for (i, v) in vals.iter().enumerate() {
            out[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    if groups.is_some() {
        put(124, &[f32::from_bits(1)]);
    } else if watertight {
        put(124, &[f32::from_bits(2)]);
    }
    put(128, &[cf[0], cf[1], cf[2], 0.0]);
    // (the fourth lane is 1 / (end - start), the linear fog's scale as the fixed function takes it; 0 for an empty range)
    let range = p.fog.end - p.fog.start;
    put(144, &[p.fog.color[0], p.fog.color[1], p.fog.color[2], if range == 0.0 { 0.0 } else { 1.0 / range }]);
    put(160, &[p.fog.start, p.fog.end, p.fog.density, p.fog.mode.code()]);
    put(176, &[p.alpha_ref, if p.fog.radial { 1.0 } else { 0.0 }, 0.0, 0.0]);
    if let Some((base, t1)) = groups {
        for (i, v) in base.iter().enumerate() {
            out[UNIFORM_OFF_GRP + i * 4..UNIFORM_OFF_GRP + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (g, t) in t1.iter().enumerate() {
            for (k, v) in t.iter().enumerate() {
                let at = UNIFORM_OFF_GROUPS + g * 16 + k * 4;
                out[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    out
}

/// The group translations of the vanilla matrix chain (VKDIFF). The original draws a section as `ModelView * T(g - camera) * T(section & 1023) *
/// T(-8) * S(1.000001) * T(8)` in `f32` (`ChunkRenderer.render`, `RenderChunk.compile`), then `projection * (that * v)`. Where a vertex lands on
/// the screen decides which texel an edge pixel takes, and a different order of the same sums moved a few vertices by a unit in the last place,
/// hence pixels (0.1 % of a scene). The shader replays the chain; this gives it the part that needs the camera in `f64`: per render origin
/// `g` (`GROUP_CELLS` squared of them, from `base`) the translation of `ModelView * T((g - camera) as f32)`. `None` when the model-view is not
/// affine (the shader then uses the combined matrix).
fn chain_groups(p: &PassParams) -> Option<([i32; 4], Vec<[f32; 4]>)> {
    use crate::emu::matrix::Mat4;
    let m = &p.model_view;
    if m[3] != 0.0 || m[7] != 0.0 || m[11] != 0.0 || m[15] != 1.0 {
        return None;
    }
    let mv = Mat4(*m);
    // (x - (x & 1023) is the vanilla render origin)
    let (bx, bz) = (((p.cam.0.floor() as i32) & !1023) - 2 * 1024, ((p.cam.2.floor() as i32) & !1023) - 2 * 1024);
    let mut t1 = Vec::with_capacity(GROUP_CELLS * GROUP_CELLS);
    for gz in 0..GROUP_CELLS as i32 {
        for gx in 0..GROUP_CELLS as i32 {
            let (rx, rz) = (bx + gx * 1024, bz + gz * 1024);
            let t = Mat4::translate((f64::from(rx) - p.cam.0) as f32, (0.0 - p.cam.1) as f32, (f64::from(rz) - p.cam.2) as f32);
            let n = mv.mul(&t).0;
            t1.push([n[12], n[13], n[14], 0.0]);
        }
    }
    Some(([bx, bz, 0, 0], t1))
}

/// The lightmap's pixels as RGBA bytes (the game's are ARGB words).
pub fn lightmap_rgba(argb: &[u32; 256]) -> [u8; 1024] {
    let mut out = [0u8; 1024];
    for (i, p) in argb.iter().enumerate() {
        out[i * 4] = (p >> 16) as u8;
        out[i * 4 + 1] = (p >> 8) as u8;
        out[i * 4 + 2] = *p as u8;
        out[i * 4 + 3] = (p >> 24) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `gluPerspective(fov, aspect, near, far)`.
    fn perspective(fov_deg: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
        let t = 1.0 / (fov_deg.to_radians() / 2.0).tan();
        let mut m = [0f32; 16];
        m[0] = t / aspect;
        m[5] = t;
        m[10] = (f + n) / (n - f);
        m[11] = -1.0;
        m[14] = 2.0 * f * n / (n - f);
        m
    }

    const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

    fn transform(m: &[f32; 16], p: [f32; 3]) -> [f32; 4] {
        let v = [p[0], p[1], p[2], 1.0];
        [0, 1, 2, 3].map(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum())
    }

    #[test]
    fn the_near_plane_is_depth_one_and_the_far_plane_depth_zero() {
        let (n, f) = (0.05f32, 512.0f32);
        let m = clip_matrix(&perspective(70.0, 16.0 / 9.0, n, f), &IDENTITY);
        let depth = |z: f32| {
            let c = transform(&m, [0.0, 0.0, -z]);
            c[2] / c[3]
        };
        assert!((depth(n) - 1.0).abs() < 1e-4, "{}", depth(n));
        assert!(depth(f).abs() < 1e-6, "{}", depth(f));
        // nearer is larger, everywhere in between
        let mut last = f32::MAX;
        for z in [0.06f32, 0.5, 1.0, 5.0, 20.0, 100.0, 300.0, 500.0] {
            let d = depth(z);
            assert!(d < last && (0.0..=1.0).contains(&d), "z {z}: {d}");
            last = d;
        }
        // the clip w is still the eye distance: the perspective divide is unchanged
        assert!((transform(&m, [0.0, 0.0, -7.0])[3] - 7.0).abs() < 1e-5);
    }

    #[test]
    fn x_and_y_are_the_gl_clip_coordinates() {
        let p = perspective(70.0, 2.0, 0.05, 256.0);
        let m = clip_matrix(&p, &IDENTITY);
        let gl = transform(&p, [1.0, 2.0, -5.0]);
        let vk = transform(&m, [1.0, 2.0, -5.0]);
        assert_eq!((vk[0], vk[1], vk[3]), (gl[0], gl[1], gl[3]));
        // only z changed: (w - z) / 2
        assert!((vk[2] - (gl[3] - gl[2]) / 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_model_view_is_applied_before_the_projection() {
        // the camera turned 90 degrees about y: a point on the -x axis is straight ahead
        let rot_y = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let m = clip_matrix(&perspective(70.0, 1.0, 0.05, 256.0), &rot_y);
        let c = transform(&m, [-10.0, 0.0, 0.0]);
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4 && (c[3] - 10.0).abs() < 1e-4, "{c:?}");
    }

    #[test]
    fn the_eye_rows_give_the_eye_space_position() {
        // translate (1, 2, 3) after a rotation about y by 90 degrees (column-major)
        let mv = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0];
        let rows = eye_rows(&mv);
        let p = [4.0f32, 5.0, 6.0, 1.0];
        let eye: Vec<f32> = rows.iter().map(|r| r.iter().zip(&p).map(|(a, b)| a * b).sum()).collect();
        let want = transform(&mv, [4.0, 5.0, 6.0]);
        assert_eq!(eye, want[..3].to_vec());
    }

    #[test]
    fn the_eye_is_the_point_the_model_view_maps_to_the_origin() {
        // a rotation about y by 90 degrees, then a translation: column-major as in `the_eye_rows_give_the_eye_space_position`
        let mv = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0];
        let e = eye_position(&mv).expect("a rigid matrix");
        let at = transform(&mv, [e[0] as f32, e[1] as f32, e[2] as f32]);
        assert!(at[0].abs() < 1e-5 && at[1].abs() < 1e-5 && at[2].abs() < 1e-5, "{e:?} -> {at:?}");
        // the identity: the eye is the origin; a pure translation by (0, 0, -4) puts it at (0, 0, 4)
        assert_eq!(eye_position(&IDENTITY), Some([0.0, 0.0, 0.0]));
        let mut back = IDENTITY;
        back[14] = -4.0;
        assert_eq!(eye_position(&back), Some([0.0, 0.0, 4.0]));
        // a mirror and a singular matrix have none
        let mut mirror = IDENTITY;
        mirror[0] = -1.0;
        assert_eq!(eye_position(&mirror), None);
        assert_eq!(eye_position(&[0.0; 16]), None);
    }

    #[test]
    fn the_gl_clip_volume_is_minus_w_to_w_in_z() {
        let (n, f) = (0.05f32, 256.0f32);
        let m = gl_clip(&perspective(70.0, 1.0, n, f), &IDENTITY);
        let z_at = |z: f64| {
            let v = [0.0, 0.0, -z, 1.0];
            let c: Vec<f64> = (0..4).map(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum()).collect();
            c[2] / c[3]
        };
        assert!((z_at(f64::from(n)) + 1.0).abs() < 1e-4 && (z_at(f64::from(f)) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_camera_splits_into_an_exact_integer_and_a_fraction() {
        assert_eq!(split_camera((156.5, 71.0, -300.25)), ([156, 71, -301], [0.5, 0.0, 0.75]));
        assert_eq!(split_camera((-0.5, 0.0, 1.0e7 + 0.125)), ([-1, 0, 10_000_000], [0.5, 0.0, 0.125]));
        let (i, f) = split_camera((12345.678, 64.9, -9876.54321));
        assert!((f64::from(i[0]) + f64::from(f[0]) - 12345.678).abs() < 1e-3);
        assert!(f.iter().all(|v| (0.0..1.0).contains(v)));
    }

    #[test]
    fn the_chain_groups_hold_the_translation_of_the_model_view_times_the_group_offset() {
        use crate::emu::matrix::Mat4;
        let mut mv = IDENTITY;
        mv[12] = 0.3;
        mv[13] = -1.7;
        mv[14] = 0.1;
        let cam = (1500.37, 70.123, -20.9);
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam,
            proj: perspective(70.0, 1.0, 0.05, 128.0),
            model_view: mv,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 1.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let (base, t1) = chain_groups(&p).expect("affine");
        // the camera is in the cell [1024, 2048) x [-1024, 0): the lowest of the five cells is two before
        assert_eq!(base, [1024 - 2048, -1024 - 2048, 0, 0]);
        assert_eq!(t1.len(), GROUP_CELLS * GROUP_CELLS);
        // the origin of cell (2, 2) is the camera's own: x 1024, z -1024
        let want = Mat4(mv).mul(&Mat4::translate((1024.0 - cam.0) as f32, (0.0 - cam.1) as f32, (-1024.0 - cam.2) as f32)).0;
        assert_eq!(t1[2 * GROUP_CELLS + 2][..3], [want[12], want[13], want[14]]);
        // a model-view that is not affine has no chain
        let mut bad = p.clone();
        bad.model_view[15] = 2.0;
        assert!(chain_groups(&bad).is_none());
        assert_eq!(i32::from_le_bytes(uniform_bytes(&bad)[124..128].try_into().unwrap()), 0, "the flag stays 0: the combined matrix is used");
    }

    #[test]
    fn fog_factors_follow_the_gl_formulas() {
        let lin = Fog { mode: FogMode::Linear, start: 20.0, end: 80.0, density: 0.0, color: [0.0; 3], radial: false };
        assert_eq!(lin.factor(0.0), 1.0, "clamped above");
        assert_eq!(lin.factor(20.0), 1.0);
        assert_eq!(lin.factor(50.0), 0.5);
        assert_eq!(lin.factor(80.0), 0.0);
        assert_eq!(lin.factor(500.0), 0.0, "clamped below");
        let exp = Fog { mode: FogMode::Exp, density: 0.1, ..lin };
        assert!((exp.factor(10.0) - (-1.0f32).exp()).abs() < 1e-6);
        let exp2 = Fog { mode: FogMode::Exp2, density: 0.1, ..lin };
        assert!((exp2.factor(10.0) - (-1.0f32).exp()).abs() < 1e-6);
        assert!((exp2.factor(20.0) - (-4.0f32).exp()).abs() < 1e-6, "squared");
        assert_eq!(Fog { mode: FogMode::Off, ..lin }.factor(1e9), 1.0);
    }

    #[test]
    fn the_uniform_block_has_the_layout_the_shader_reads() {
        let fog = Fog { mode: FogMode::Linear, start: 10.0, end: 40.0, density: 0.5, color: [0.25, 0.5, 0.75], radial: true };
        let mut mv = IDENTITY;
        mv[12] = 9.0;
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam: (156.5, 71.25, -300.5),
            proj: perspective(70.0, 1.0, 0.05, 128.0),
            model_view: mv,
            fog,
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let b = uniform_bytes(&p);
        assert_eq!(b.len(), UNIFORM_SIZE);
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let i = |at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        // (an affine model-view: the shader replays the original's chain, so the matrix is the projection alone, and the chain flag is set)
        for (k, w) in p.proj.iter().enumerate() {
            assert_eq!(f(k * 4), *w, "proj[{k}]");
        }
        assert_eq!(i(124), 1, "the chain flag");
        assert_eq!([f(64), f(68), f(72), f(76)], [1.0, 0.0, 0.0, 9.0], "mv row 0 carries the translation");
        assert_eq!([f(80), f(84), f(88), f(92)], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!([f(96), f(100), f(104), f(108)], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!([i(112), i(116), i(120)], [156, 71, -301]);
        assert_eq!([f(128), f(132), f(136)], [0.5, 0.25, 0.5]);
        assert_eq!([f(144), f(148), f(152), f(156)], [0.25, 0.5, 0.75, 1.0 / 30.0]);
        assert_eq!([f(160), f(164), f(168), f(172)], [10.0, 40.0, 0.5, 1.0]);
        assert_eq!([f(176), f(180)], [0.1, 1.0]);
        // (the mip lanes are zero until the renderer sets them: the atlas is read at level 0)
        assert_eq!([f(184), f(188)], [0.0, 0.0]);
        let mut b = b;
        set_mip_lanes(&mut b, &AtlasTiles { tile: 16, big: vec![[32, 0, 32], [0, 64, 48]] }, 5, 8.0);
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!([f(176), f(180), f(184), f(188)], [0.1, 1.0, 16.0, 5.0], "the lanes sit after the alpha reference and the radial flag");
        assert_eq!(UNIFORM_OFF_MIP + 8, UNIFORM_OFF_CURVE, "and before the fog curve");
        let big = |i: usize| [f(UNIFORM_OFF_BIG + i * 16), f(UNIFORM_OFF_BIG + i * 16 + 4), f(UNIFORM_OFF_BIG + i * 16 + 8)];
        assert_eq!((big(0), big(1), big(2)), ([32.0, 0.0, 32.0], [0.0, 64.0, 48.0], [0.0; 3]), "the sprites bigger than the tile follow the fog curve; unused entries have edge 0");
        assert_eq!(f(UNIFORM_OFF_ANISOTROPY), 8.0, "cam_frac.w");
        assert_eq!(UNIFORM_OFF_BIG, 320);
        assert_eq!(UNIFORM_SIZE, 448 + 16 + 16 + 25 * 16 + 16 + 32 * 16 + 32 * 16 + 16 + 128, "the 32 lights, then their 32 cones (LIGHT-HELMET), then the seam lane, then the atmosphere block (ATM-4)");
        assert_eq!(UNIFORM_OFF_ATMOS % 16, 0, "a std140 struct member starts on 16");
        assert_eq!((UNIFORM_OFF_DYN, UNIFORM_OFF_DYN_LIGHTS), (880, 896), "the dynamic lights' count (a uvec4) and the 32 lights follow the render origins' translations");
        assert_eq!(UNIFORM_OFF_AA, 448);
        // (the anti-aliasing lane is 0 until a pass for a multisampled world sets it)
        assert_eq!(f(UNIFORM_OFF_AA), 0.0);
        set_a2c(&mut b, 4);
        assert_eq!(f32::from_le_bytes(b[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].try_into().unwrap()), 4.0);
        assert!(b[UNIFORM_OFF_AA + 4..UNIFORM_OFF_GRP].iter().all(|v| *v == 0));
    }

    #[test]
    fn the_dynamic_lights_are_written_camera_relative_after_their_count_and_no_light_leaves_the_block_zero() {
        use super::super::dynlight::{DynLight, DynLights};
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam: (100.5, 64.0, -20.25),
            proj: IDENTITY,
            model_view: IDENTITY,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let plain = uniform_bytes(&p);
        let mut b = plain;
        set_dyn_lights(&mut b, &DynLights::default(), p.cam);
        assert_eq!(b, plain, "no lights: the block is untouched");
        set_dyn_lights(&mut b, &DynLights::new(&[DynLight::point([101.5, 66.0, -20.0], 14.0), DynLight::point([90.0, 60.0, -25.0], 7.0)]), p.cam);
        let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!(u(UNIFORM_OFF_DYN), 2);
        assert_eq!([f(UNIFORM_OFF_DYN_LIGHTS), f(UNIFORM_OFF_DYN_LIGHTS + 4), f(UNIFORM_OFF_DYN_LIGHTS + 8), f(UNIFORM_OFF_DYN_LIGHTS + 12)], [1.0, 2.0, 0.25, 14.0]);
        assert_eq!([f(UNIFORM_OFF_DYN_LIGHTS + 16), f(UNIFORM_OFF_DYN_LIGHTS + 28)], [-10.5, 7.0]);
        assert_eq!(f(UNIFORM_OFF_DYN_LIGHTS + 32), 0.0, "unused entries are zero");
        assert_eq!(&b[..UNIFORM_OFF_DYN], &plain[..UNIFORM_OFF_DYN], "nothing before the lights' block changes");
        assert!(b[UNIFORM_OFF_DYN_CONES..UNIFORM_OFF_SEAM].iter().all(|v| *v == 0), "point lights leave the cones' block zero");
        // a cone writes its axis and reach beside its light
        let mut c = plain;
        let cone = super::super::dynlight::Cone { dir: [0.0, 0.0, 1.0], reach: 28.0 };
        set_dyn_lights(&mut c, &DynLights::new(&[DynLight { pos: [101.5, 66.0, -20.0], level: 7.0, cone: Some(cone) }]), p.cam);
        let g = |at: usize| f32::from_le_bytes(c[at..at + 4].try_into().unwrap());
        assert_eq!([g(UNIFORM_OFF_DYN_CONES), g(UNIFORM_OFF_DYN_CONES + 4), g(UNIFORM_OFF_DYN_CONES + 8), g(UNIFORM_OFF_DYN_CONES + 12)], [0.0, 0.0, 1.0, 28.0]);
        assert_eq!(g(UNIFORM_OFF_DYN_CONES + 28), 0.0);
        assert_eq!(UNIFORM_OFF_ATMOS, UNIFORM_OFF_DYN_CONES + 512 + 16, "the cones, then the seam lane, then the atmosphere block");
    }

    #[test]
    fn the_glow_lanes_sit_beside_the_light_count_and_off_leaves_the_block_alone() {
        use crate::terrain::{DynLight, DynLights};
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam: (1.0, 2.0, 3.0),
            proj: perspective(70.0, 1.0, 0.05, 128.0),
            model_view: IDENTITY,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let plain = uniform_bytes(&p);
        let mut b = plain;
        set_glow_lanes(&mut b, 0, 5);
        assert_eq!(b, plain, "glow 0 is off: the block is what it was without Shine");
        set_glow_lanes(&mut b, 60, 5);
        fn u(b: &[u8], at: usize) -> u32 {
            u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
        }
        assert_eq!((u(&b, UNIFORM_OFF_DYN), u(&b, UNIFORM_OFF_DYN + 4), u(&b, UNIFORM_OFF_DYN + 8), u(&b, UNIFORM_OFF_DYN + 12)), (0, 60, 5, 0), "y = the glow, z = the mask's levels, x stays the lights' count");
        assert_eq!(&b[..UNIFORM_OFF_DYN], &plain[..UNIFORM_OFF_DYN]);
        assert_eq!(&b[UNIFORM_OFF_DYN + 16..], &plain[UNIFORM_OFF_DYN + 16..], "nothing after the lane changes");
        // the lights' count and the glow live together
        set_dyn_lights(&mut b, &DynLights::new(&[DynLight::point([1.5, 2.0, 3.0], 14.0)]), p.cam);
        assert_eq!((u(&b, UNIFORM_OFF_DYN), u(&b, UNIFORM_OFF_DYN + 4)), (1, 60));
        set_glow_lanes(&mut b, 200, 0);
        assert_eq!((u(&b, UNIFORM_OFF_DYN + 4), u(&b, UNIFORM_OFF_DYN + 8)), (100, 1), "at most 100 per cent, at least one level");
    }

    #[test]
    fn the_watertight_block_carries_the_combined_matrix_and_mode_two() {
        let mut mv = IDENTITY;
        mv[12] = 9.0;
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam: (156.5, 71.25, -300.5),
            proj: perspective(70.0, 1.0, 0.05, 128.0),
            model_view: mv,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let b = uniform_bytes_for(&p, true);
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let i = |at: usize| i32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!(i(124), 2, "the watertight flag");
        for (k, w) in clip_matrix(&p.proj, &p.model_view).iter().enumerate() {
            assert_eq!(f(k * 4), *w, "mvp[{k}]");
        }
        assert_eq!([i(112), i(116), i(120)], [156, 71, -301], "the camera split is the same");
        // (the render-origin table of the vanilla chain is not written)
        assert!(b[UNIFORM_OFF_GRP..].iter().all(|&v| v == 0));
        assert_eq!(uniform_bytes_for(&p, false), uniform_bytes(&p), "off is the original's block");
    }

    /// The shader's watertight placement (`rel = (origin - cam_floor + local) - cam_frac`) in `f32`: a corner shared by two sections is the same
    /// bits whichever section it is reached through (what keeps the rasteriser from leaving a crack between their quads).
    #[test]
    fn a_corner_shared_by_two_sections_is_the_same_bits_in_the_watertight_placement() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2000 {
            let cam = ((next() % 4_000_000) as f64 / 1000.0 - 2000.0, (next() % 256_000) as f64 / 1000.0, (next() % 4_000_000) as f64 / 1000.0 - 2000.0);
            let (cf, frac) = split_camera(cam);
            // a corner on the seam between the section at x0 and the one 16 blocks on (local x 16 and 0)
            let o = [((next() % 40_000) as i32 - 20_000) & !15, (next() % 16) as i32 * 16, ((next() % 40_000) as i32 - 20_000) & !15];
            let place = |origin: [i32; 3], local: [f32; 3]| -> [u32; 3] {
                std::array::from_fn(|a| (((origin[a] - cf[a]) as f32 + local[a]) - frac[a]).to_bits())
            };
            let (ly, lz) = ((next() % 17) as f32, (next() % 17) as f32);
            let a = place(o, [16.0, ly, lz]);
            let b = place([o[0] + 16, o[1], o[2]], [0.0, ly, lz]);
            assert_eq!(a, b, "cam {cam:?} origin {o:?}");
        }
    }

    #[test]
    fn the_fade_lanes_are_off_in_a_plain_block_and_sit_in_the_anti_aliasing_vec4() {
        let p = PassParams {
            layer: 0,
            depth_only: false,
            cam: (0.0, 0.0, 0.0),
            proj: IDENTITY,
            model_view: IDENTITY,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        };
        let plain = uniform_bytes(&p);
        let mut off = plain;
        set_fade_lanes(&mut off, 0.0, 12.0, true);
        assert_eq!(off, plain, "no fade time leaves the block as it was");
        let mut on = plain;
        set_fade_lanes(&mut on, 0.6, 12.5, true);
        let f = |at: usize| f32::from_le_bytes(on[at..at + 4].try_into().unwrap());
        assert_eq!(UNIFORM_OFF_FADE, UNIFORM_OFF_AA + 4, "aa.y");
        assert_eq!([f(UNIFORM_OFF_FADE), f(UNIFORM_OFF_FADE + 4), f(UNIFORM_OFF_FADE + 8)], [0.6, 12.5, 1.0]);
        let mut dithered = plain;
        set_fade_lanes(&mut dithered, 0.6, 12.5, false);
        assert_eq!(f32::from_le_bytes(dithered[UNIFORM_OFF_FADE + 8..UNIFORM_OFF_FADE + 12].try_into().unwrap()), 0.0, "aa.w = 0 for the dithered passes");
        assert_eq!(&on[..UNIFORM_OFF_FADE], &plain[..UNIFORM_OFF_FADE], "aa.x and everything before it is untouched");
        assert_eq!(&on[UNIFORM_OFF_FADE + 12..], &plain[UNIFORM_OFF_FADE + 12..], "so is everything after aa.w");
    }

    #[test]
    fn the_fade_is_a_smoothstep_from_see_through_to_opaque() {
        assert_eq!(fade_amount(10.0, 10.0, 0.6), 0.0, "just made: see-through");
        assert!((fade_amount(10.3, 10.0, 0.6) - 0.5).abs() < 1e-5, "half way");
        assert_eq!(fade_amount(10.6, 10.0, 0.6), 1.0);
        assert_eq!(fade_amount(500.0, 10.0, 0.6), 1.0, "an old section is untouched");
        assert_eq!(fade_amount(9.0, 10.0, 0.6), 0.0, "(a clock behind the section clamps)");
        assert_eq!(fade_amount(10.0, 10.0, 0.0), 1.0, "no fade time: the section's own colour");
        let (a, b) = (fade_amount(10.1, 10.0, 0.6), fade_amount(10.2, 10.0, 0.6));
        assert!(0.0 < a && a < b && b < 0.5, "rising: {a} {b}");
    }

    #[test]
    fn the_lightmap_words_become_rgba_bytes() {
        let mut px = [0u32; 256];
        px[0] = 0xFF11_2233;
        px[255] = 0x8040_2010;
        let b = lightmap_rgba(&px);
        assert_eq!(&b[..4], &[0x11, 0x22, 0x33, 0xFF]);
        assert_eq!(&b[1020..], &[0x40, 0x20, 0x10, 0x80]);
    }

    #[test]
    fn the_seam_ramp_weights_are_one_at_the_edge_and_zero_a_chunk_in() {
        assert_eq!(seam_weight(0.0), 1.0);
        assert_eq!(seam_weight(-5.0), 1.0, "outside the real terrain: clamped");
        assert_eq!(seam_weight(8.0), 0.5);
        assert_eq!(seam_weight(16.0), 0.0);
        assert_eq!(seam_weight(300.0), 0.0, "the rest of the real terrain is untouched");
        let mut last = 2.0;
        for d in 0..=20 {
            let w = seam_weight(d as f32);
            assert!(w <= last, "monotone");
            last = w;
        }
        let rect = [-64.0, -64.0, 64.0, 64.0];
        assert_eq!(seam_distance(rect, 0.0, 0.0), 64.0);
        assert_eq!(seam_distance(rect, 60.0, 0.0), 4.0);
        assert_eq!(seam_distance(rect, 0.0, -63.0), 1.0, "the nearer of the four edges");
        assert_eq!(seam_weight(seam_distance(rect, 0.0, 0.0)), 0.0, "the middle is real terrain, as vanilla");
    }

    #[test]
    fn the_seam_light_is_the_vertex_light_without_weight_and_the_flat_one_at_the_edge() {
        assert_eq!(seam_light([3.0, 12.0], [15.0, 0.0], 0.0), [3.0, 12.0], "no weight: bit for bit the vertex light");
        assert_eq!(seam_light([3.0, 12.0], [15.0, 0.0], 1.0), [15.0, 0.0]);
        assert_eq!(seam_light([4.0, 8.0], [8.0, 4.0], 0.5), [6.0, 6.0]);
    }

    #[test]
    fn the_shared_colour_formula_leaves_the_exact_renderers_product_alone() {
        // the exact renderer's `t * color * lm`, left to right: shade 1.0 and a lightmap alpha of 1.0 are exact no-ops
        let (t, c, lm) = ([0.3f32, 0.5, 0.9, 0.7], [0.25f32, 0.6, 1.0, 0.9], [0.8f32, 0.7, 0.6, 1.0]);
        let old = [t[0] * c[0] * lm[0], t[1] * c[1] * lm[1], t[2] * c[2] * lm[2], t[3] * c[3] * lm[3]];
        assert_eq!(water_rgba(t, [c[0], c[1], c[2]], 1.0, lm, c[3]), old);
        // the distant terrain: the same colour for the same inputs, whichever side computes it (tint x shade given apart or folded into the vertex colour)
        let far = water_rgba(t, [0.25, 0.5, 1.0], 0.8, lm, 0.9);
        let near = water_rgba(t, [0.25 * 0.8, 0.5 * 0.8, 1.0 * 0.8], 1.0, lm, 0.9);
        for k in 0..4 {
            assert!((far[k] - near[k]).abs() < 1e-6, "channel {k}");
        }
    }

    #[test]
    fn the_seam_lane_is_zero_without_a_rect_and_the_wgsl_twins_agree() {
        let mut b = [0u8; UNIFORM_SIZE];
        set_seam_lane(&mut b, None);
        assert!(b[UNIFORM_OFF_SEAM..].iter().all(|v| *v == 0));
        assert_eq!(UNIFORM_OFF_ATMOS + crate::atmos::BYTES, UNIFORM_SIZE, "the atmosphere block is the last of the block (ATM-4)");
        set_seam_lane(&mut b, Some([-32.0, -48.0, 96.0, 112.0]));
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!([f(UNIFORM_OFF_SEAM), f(UNIFORM_OFF_SEAM + 4), f(UNIFORM_OFF_SEAM + 8), f(UNIFORM_OFF_SEAM + 12)], [-32.0, -48.0, 96.0, 112.0]);
        assert_eq!(UNIFORM_OFF_SEAM + 16, UNIFORM_OFF_ATMOS, "the atmosphere block (ATM-4) follows the lane (`Pass.seam`)");
        let part = include_str!("../../shaders/parts/seam.wgsl");
        assert!(part.contains(&format!("const SEAM_RAMP_BLOCKS: f32 = {SEAM_RAMP_BLOCKS:.1};")));
        assert!(part.contains("clamp(1.0 - d / SEAM_RAMP_BLOCKS, 0.0, 1.0)"));
        assert!(part.contains("texel.rgb * tint * shade * lm.rgb, texel.a * alpha_k * lm.a"));
        for shader in [include_str!("../../shaders/terrain.wgsl"), include_str!("../../shaders/lod.wgsl")] {
            assert!(shader.contains("//#include \"parts/seam.wgsl\""));
            assert!(shader.contains("water_rgba("));
        }
        assert!(include_str!("../../shaders/terrain.wgsl").contains("mix(f.light, f.light_flat, f.ramp)"));
    }

    #[test]
    fn the_water_ramp_leaves_one_layer_of_water_over_the_seam_and_the_wgsl_twins_agree() {
        // the weight: all distant water at the edge (and outside), none a band in, in between smooth and falling
        assert_eq!(seam_water_weight(-3.0), 1.0);
        assert_eq!(seam_water_weight(0.0), 1.0);
        assert_eq!(seam_water_weight(SEAM_WATER_BAND), 0.0);
        assert_eq!(seam_water_weight(300.0), 0.0, "the rest of the real water is untouched");
        assert!((seam_water_weight(SEAM_WATER_BAND / 2.0) - 0.5).abs() < 1e-6);
        let mut last = 1.0;
        for i in 0..=80 {
            let w = seam_water_weight(i as f32 * 0.1);
            assert!(w <= last + 1e-6, "monotone");
            last = w;
        }
        // the two layers together (the distant one first, `a w`, then the real one over it) are the one layer of alpha `a`, for any weight (the transmittance is exact)
        for a in [0.2f32, 0.5, 0.7, 0.9] {
            assert_eq!(seam_real_alpha(a, 0.0), a, "no distant water: the real alpha is untouched");
            assert_eq!(seam_real_alpha(a, 1.0), 0.0, "all distant water: the real water is gone");
            for i in 0..=10 {
                let w = i as f32 / 10.0;
                let through = (1.0 - a * w) * (1.0 - seam_real_alpha(a, w));
                assert!((through - (1.0 - a)).abs() < 1e-5, "a {a} w {w}: {through}");
            }
        }
        let part = include_str!("../../shaders/parts/seam.wgsl");
        assert!(part.contains(&format!("const SEAM_WATER_BAND: f32 = {SEAM_WATER_BAND:.1};")));
        assert!(part.contains("1.0 - smoothstep(0.0, SEAM_WATER_BAND, d)"));
        assert!(part.contains("a * (1.0 - w) / max(1.0 - a * w, 1.0e-4)"));
        let terrain = include_str!("../../shaders/terrain.wgsl");
        assert!(terrain.contains("seam_real_alpha(c.a, seam_water_weight(SEAM_RAMP_BLOCKS * (1.0 - f.ramp)))"));
        let lod = include_str!("../../shaders/lod.wgsl");
        assert!(lod.contains("water_k = seam_water_weight(d)") && lod.contains("a = water.a * water_k;"));
    }

    #[test]
    fn only_the_translucent_colour_pass_with_a_seam_marks_the_water_ramp() {
        let mut b = [0u8; UNIFORM_SIZE];
        set_water_seam(&mut b);
        assert_eq!(f32::from_le_bytes(b[UNIFORM_OFF_AA..UNIFORM_OFF_AA + 4].try_into().unwrap()), -1.0);
        assert!(b[UNIFORM_OFF_AA + 4..UNIFORM_OFF_GRP].iter().all(|v| *v == 0), "the fade lanes are not touched");
    }

    /// User 2026-11-25 (screenshot of the bug): the client (`chunk_fade::FadeOptions::native_seconds`) always hands the native terrain 0 s, whatever the Fade In
    /// switch says (it is the LOD's). A remesh or first load of a chunk with leaves (opaque / cut-out layer) and water (translucent layer, depth-only and
    /// blended passes) must then not dither or fade: every pass block stays the plain one and every section's fade is 1.
    #[test]
    fn with_no_fade_seconds_a_remesh_or_first_load_of_a_chunk_with_water_and_leaves_never_dithers() {
        use crate::terrain::book::{Book, LayerShape};
        let secs = 0.0;
        let mut book = Book::new();
        let key = (1, 2, 3);
        let counts = [Some(8), Some(8)];
        let mut seen = Vec::new();
        for (k, now) in [(key, 10.0), (key, 500.0), ((9, 9, 9), 900.0)] {
            let ins = book.insert(k, 0, counts, [LayerShape::default(); 2], book.first_drawn_for(k, now), 1);
            seen.push((book.section(ins.slot).unwrap().first_drawn, now));
        }
        for (fd, now) in seen {
            for dt in [0.0, 0.05, 0.3] {
                assert_eq!(fade_amount(now + dt, fd, secs), 1.0, "no fade at {now} + {dt}");
            }
        }
        for (layer, depth_only) in [(0, false), (1, true), (1, false)] {
            let p = PassParams {
                layer,
                depth_only,
                cam: (0.0, 0.0, 0.0),
                proj: IDENTITY,
                model_view: IDENTITY,
                fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
                alpha_ref: 0.1,
                lightmap: [0; 256],
            };
            let plain = uniform_bytes(&p);
            let mut block = plain;
            set_fade_lanes(&mut block, secs, 500.0, layer == 1 && !depth_only);
            assert_eq!(block, plain, "layer {layer} depth_only {depth_only} keeps the plain pass block");
        }
    }
}
