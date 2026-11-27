// LOD slice L3: distant terrain (docs/extensions/lod/PLAN.md section 5). One instance per 8-byte quad (mc-lod mesh.rs), six vertices per instance.
// The vertex shader builds the rectangle from the packed quad; the fragment shader samples the block's own texture (LK-2: a layer of the tile array,
// one 2D array image with the mip chain of every tile), tiled once per block over the merged rectangle at level 0 (world-space tiling; far-look slice: from level 1
// on the tile is stretched ONCE over each voxel face, the UV scaled by 1 / voxel size, and sampled from the mip that matches its screen size), and applies vanilla's face
// shading, the lightmap, the biome tint and the fog of the pass. Fragments over a column the exact renderer draws are discarded.
// The look by screen size (docs/extensions/lod/LOOK-IMPL.md section 1): tier A (a texel is at most TIER_A_RATE pixels, the terrain has no mipmaps): the
// tile's level 0, point sampled, the real chunks' look; tier B: trilinear + anisotropic, one level sharper than the footprint says (BIAS). No grain (far-look
// slice, user 2026-11-18): level 0 is the block texture and nothing else; levels >= 1 (a voxel face = one stretched texture) carry a fixed subtle luminance
// variation per voxel face (DH style: 4 steps of at most frame.look.y, 5 %), fading out as the voxel shrinks under a few pixels (`far_variation`, mirrored by `look.rs`).
// LK-3 foliage (the layer count is scaled by frame.camf.w (LEAF_K), the shade of what the holes of a filtered face show is frame.cam.w) (leaves tiles, flag bit 2 of the tile table; the quad's leaf depth - 1 in word 0 bits 30..31 and, at levels >= 1, the fill quartile in the leaves'
// meta bits 2..3): a leaf face stands for n = min(1 + depth * voxel * fill, 8) layers of leaves. Tier A (the real chunks' look): a hole of the texture shows the
// mean colour of the leaves behind it with the chance the deeper layers cover it, else the sky; tier B and C: the filtered coverage alpha becomes 1 - (1 - a)^n
// and is tested against a hashed threshold in world texels of the sampled mip level (the holes sit still when the camera moves; Wyman and McGuire's remap keeps
// the threshold uniform while two levels of the hash are blended), or with multisampling goes out as alpha-to-coverage (entry point `fs_a2c`).
// LK-4 biome tint: the quads carry no biome. The grass, foliage and water tint (kinds 1..3) is read per fragment from the tint clipmap (binding 8, lod_tint.rs in the
// client): six levels of 256 x 256 texels of 1 .. 32 blocks, toroidal. Level 0 is point sampled per block (vanilla's blended colour), the others are sampled
// bilinearly (the blend across texels is the far-away biome blend); a fragment reads its quad's level, or the first coarser one whose window holds it.
// LK-5 ambient occlusion (frame.ao.x = 1 with Smooth Lighting on; binding 9, the side data, `lod/mod.rs` SIDE_*): vanilla's corner rule on the occupancy bits of the
// section and a one-voxel apron (opaque blocks only, 34^3 bits per section, word 0 of a section's side data = flags): for each corner of the voxel face the two
// side voxels and the diagonal one in the layer in front of the face give k = s1 + s2 + (s1 && s2 ? 1 : c) and an AO of 1 - 0.2 k, interpolated bilinearly over the
// voxel face (vanilla's per-vertex AO); a voxel of 2^L blocks keeps the gradient one block wide. The factor multiplies the colour before the lightmap. Water gets none.
// LK-6 plant cards (face values 6 and 7 of a quad, level 0 only; `mc-lod` mesh.rs): a plant drawn as crossed squares gets two 1 x 1 quads, the two diagonals of vanilla's
// `drawCrossedSquares` (corners 0.5 +- 0.45 in x and z, one block high), each facing the eye (the corners run the other way when the eye is behind the card's plane, so the
// back-face culling of the pass keeps it). The fragment shader treats a card as a side face with the plant's own tile (face 2 / 3 of its state), no directional shade and
// no AO. Slice 5 (distant plants): the cards are the real plants of the first stretch of LOD beyond the real chunks: full weight up to frame.ao.y blocks from the camera (Chebyshev,
// the real chunks' radius + 64), fading out (hashed, so the cut-out stays stable) to frame.ao.z (+ 96), where the cull drops them; tall grass keeps vanilla's position jitter (the
// quad's w / h fields and biome field hold its three hash nibbles). The ground takes over with the same smoothstep: the grass top of a block mixes toward the tall grass tile's mean
// colour by the column's plant cover (the alpha of the grass tint clipmap, from the biome's decorator count), so the far ground keeps the speckle's tone.
// Clip space is the pass' reverse-Z (the CPU passes GL's matrices; the viewport has a negative height, as the particle pass does).

struct Frame {
    proj: mat4x4<f32>,
    mv: mat4x4<f32>,
    fog_color: vec4<f32>,
    // mode (0 off, 1 linear, 2 exp, 3 exp2, 4 curve: the amount at distance / end from `curve`), start, end, density
    fog: vec4<f32>,
    // x: radial fog, y: alpha reference of the opaque pass, z: water alpha, w: the layer (0 solid, 1 water)
    misc: vec4<f32>,
    // the camera's block position (floored, exact in f32 inside the world)
    cam: vec4<f32>,
    // the same floored position as integers (the indirect path forms a section's offset in integers); w: the debug view (LK-0, `MC_LOD_DEBUG`, 0 = none)
    cami: vec4<i32>,
    camf: vec4<f32>,
    // the cover window: the lowest chunk x and z, the edge in chunks, the ring flag
    win: vec4<i32>,
    // LK-2: x the terrain's mip levels (0 = vanilla point sampling), y the noise intensity, z the point tier's limit (texels a pixel), w the gradient bias
    look: vec4<f32>,
    // LK-5: x the ambient occlusion strength (0 off, 1 on); slice 5: y, z the Chebyshev distances (blocks from the camera) where the plant cards start to fade and where they are gone
    // (z = 0: Distant Plants off); w the Chebyshev distance up to which the pass point-samples like the real terrain without mip levels (0 = the usual tiers)
    ao: vec4<f32>,
    // the lightmap, ARGB, index = sky * 16 + block
    lightmap: array<vec4<u32>, 64>,
    // bit (cz * edge + cx) of the window set: the exact renderer draws that chunk column
    mask: array<vec4<u32>, 512>,
    // the fog curve's 16 points (x, y, x, y per vec4), used with fog mode 4 (`parts/lod_fog.wgsl`; the terrain pass' lane)
    curve: array<vec4<f32>, 8>,
    // V2 level morph: x the selection's quality / focal (the cull's `sel.x`, the same number), y the blocks a voxel of the top level spans (it has no parent),
    // z where the ramp starts (a fraction of the switch distance), w on (0 / 1)
    morph: vec4<f32>,
    // V2 level morph: the square of the real chunks relative to the camera, blocks (x0, z0, x1, z1); zeros without one
    cover: vec4<f32>,
    // V2 thin dither: x the selection's quality / focal, y the band's start (a fraction of the switch distance; 0 = off), z the angle of a pattern cell (radians), w V2-6:
    // the threshold's offset of this frame (TAAU on: the golden-ratio sequence of the frame index, the history averages the pattern; else 0)
    dither: vec4<f32>,
    // V2 thin dither: the view ray through framebuffer point (0, 0) and its change per pixel along x and y (camera-relative world axes, one common scale); ray0.w: LOD-HAZE: the haze's strength (0 = off)
    ray0: vec4<f32>,
    rayx: vec4<f32>,
    rayy: vec4<f32>,
    // LOD-SEAM-WATER: the outer edge of the real terrain in world blocks (min x, min z, max x, max z; the terrain pass' `seam`), zeros = none
    seam: vec4<f32>,
    // ATM-4 (the biome atmosphere's Full fog, `parts/atmos.wgsl`): the haze block, the last of the uniform; zeros (density 0) = the output is what it was without it
    atm: Atmos,
}

struct Pc {
    // xyz: the section's minimum corner relative to the camera (blocks), w: blocks per voxel (the direct path; the indirect one reads the table)
    origin: vec4<f32>,
    // x: layer, y: level (unused by the shader), z: the side data offset, w: the V2 thin dither role (cull.rs ROLE_CHILD | ROLE_FADE)
    info: vec4<u32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
// per tile: x = layer of the tile array, y = the sprite's edge in texels (0: only the mean colour), z = mean colour (RGBA8), w = flags (bit 0 cut-out, bit 1 animated, bit 3 world-tiled water / ice, bits 8.. the still copy's layer + 1)
@group(0) @binding(1) var<storage, read> tiles: array<vec4<u32>>;
// per (state * 6 + face): tile index | tint kind << 16
@group(0) @binding(2) var<storage, read> faces: array<u32>;
// per (biome * 8 + kind): 0x00RRGGBB
@group(0) @binding(3) var<storage, read> tints: array<u32>;
// LK-2: the block textures, a layer per tile (the tile table's word 0), the mip chain of each (RGBA8, coverage alpha)
@group(0) @binding(4) var tile_tex: texture_2d_array<f32>;
// the section table of the indirect path (lod/cull.rs): [x, y, z, meta, ...] sixteen words a slot
@group(0) @binding(5) var<storage, read> sections: array<u32>;
@group(0) @binding(6) var s_point: sampler;
@group(0) @binding(7) var s_tri: sampler;
// LK-4: words 0..11 the origins (x, z) of the six windows in texels, from word 16 18 layers (level * 3 + kind - 1) of 256 x 256 texels 0xAARRGGBB, row z & 255, column x & 255
@group(0) @binding(8) var<storage, read> tint_clip: array<u32>;
// LK-5: per section (offset = word 13 of its table entry, 0xFFFFFFFF = none): word 0 flags (bit 0: the occupancy follows), then the occupancy, bit
// (x + 1) + 34 * ((z + 1) + 34 * (y + 1)) of section-local voxel (x, y, z), -1..32 on each axis
@group(0) @binding(9) var<storage, read> side: array<u32>;

// far-look slice: a voxel of more than FAR_SCALE blocks (level >= 1) draws its tile once over the face; its variation fades in between VAR_PX0 and VAR_PX1 pixels a voxel
const FAR_SCALE: f32 = 1.5;
// user 2026-11-25: voxels of this many blocks or more (level >= 3) take the tile's mean colour, not its texture (see `fs_main`)
const FLAT_SCALE: f32 = 8.0;
// LOD-PT0718-B (L-g, user 2026-11-21): the leaves of the voxel sizes up to this (levels 0 .. 2: 1, 2, 4 blocks) have real inner faces behind their holes (mc-lod `leaf_layers`: 4, 3, 2 layers),
// so they keep their holes (the filtered coverage, hashed) instead of the opaque far-leaf look, and their quads' depth field counts only the leaves behind the LAST drawn layer
// (0 in front of it: one layer); from the next size on the shell is plain (opaque far leaves, the depth field = depth - 1).
const LEAF_OPEN_SCALE: f32 = 4.0;
const VAR_PX0: f32 = 1.0;
const VAR_PX1: f32 = 4.0;
// far leaves: the darkening a fill quartile of a coarse leaf voxel adds (opaque: the sparser the foliage, the darker the shade it shows)
const FAR_LEAF_FILL_DARK: f32 = 0.05;
// far leaves: how far the hole shade (frame.cam.w) is eased toward 1: the holes of a far canopy show the bright ground and snow behind, not a dark void (tuned on the taiga shots)
const FAR_LEAF_HOLE_EASE: f32 = 0.5;
// LK-3: the shade of the leaves seen through a hole of a point-sampled leaf face, the most layers of foliage a face counts
const LEAF_BEHIND_SHADE: f32 = 0.8;
// snow on far canopies: the snow's colour and how much of it covers the leaf top (the cold flag is the alpha of the clipmap's foliage layer)
const SNOW_COLOR: vec3<f32> = vec3<f32>(0.95, 0.97, 1.0);
const SNOW_CAP: f32 = 0.65;
// lod-look-2: the SIDES of a cold far leaf voxel keep SNOW_SIDE_KEEP of their own colour plus SNOW_SIDE_TINT, SNOW_SIDE_MIX of the way, at the full far px ramp
const SNOW_SIDE_MIX: f32 = 0.5;
const SNOW_SIDE_KEEP: f32 = 0.8;
const SNOW_SIDE_TINT: vec3<f32> = vec3<f32>(0.05, 0.07, 0.06);
// ... and how far the snow takes the directional face shade of a TOP toward 1: the share of the cap
const SNOW_LIFT: f32 = 0.6;
const SNOW_CAP_NEAR: f32 = 0.4;
const SNOW_PX_NEAR: f32 = 0.08;
// LOD-SNOWGRASS (user 2026-11-25, far snow shimmers): a snow top thinner than SNOW_THIN0 pixels on the screen (a tier seen at a grazing angle) has lost its white to the
// sides around it (the pixel's coverage); from SNOW_THIN1 pixels up it is the flat white as before. `snow_thin` in look.rs is the CPU mirror.
const SNOW_THIN0: f32 = 0.4;
const SNOW_THIN1: f32 = 2.0;
const SNOW_THIN_KEEP: f32 = 0.15;
const SNOW_THIN_SIDE: f32 = 0.6;
// ... and the white top of a leaf canopy (a snow cap) that is thin on the screen is dimmed by up to SNOW_THIN_DIM, by how far its luminance lies over SNOW_BRIGHT0 .. SNOW_BRIGHT1.
// LOD-PT22-SHADE (user 2026-11-26): bright GROUND (sand, snow, snow layers) is never dimmed; the thickness of a cap is measured on the merged quad (its extent toward the camera)
const SNOW_THIN_DIM: f32 = 0.4;
const SNOW_BRIGHT0: f32 = 0.65;
const SNOW_BRIGHT1: f32 = 0.9;
const SNOW_PX_FAR: f32 = 0.2;
const LEAF_LAYERS_MAX: f32 = 8.0;
// LOD-PT22-SHADE: point sampling and the open leaf holes (cut per texel) last only while a pixel holds at most TEXEL_RATE_MAX texels (look.rs `point_sampled` / `leaf_holes_open`);
// beyond it the filtered colour (and, for a leaf, the opaque coverage-shaded far-leaf path) is drawn: a sub-pixel texel pattern only shimmers
const TEXEL_RATE_MAX: f32 = 1.0;
// LK-4: the clipmap's levels, the texels of a window's edge, the margin kept inside a window (texels)
const CLIP_LEVELS: u32 = 6u;
const CLIP_EDGE: i32 = 256;
const CLIP_HALF_VALID: i32 = 120;
// LK-5: the AO a solid neighbour takes off a corner (vanilla's ao_light 0.2 against 1.0, averaged over four samples), the edge of the occupancy cube, no side data
const AO_STEP: f32 = 0.2;
const OCC_EDGE: i32 = 34;
const NO_SIDE: u32 = 0xFFFFFFFFu;
// slice 5: the state (block 31, meta 1) whose tile's mean colour the far ground takes on (tall grass), the card's jitter in blocks (mc-lod mesh.rs `card_jitter_*`)
const PLANT_STATE: u32 = 497u;
const JITTER_XZ: f32 = 0.5 / 15.0;
const JITTER_Y: f32 = 0.2 / 15.0;
// lod-fix-e: a card's height at the end of the plants' band (a share of a block), and how far its texel contrast flattens toward the tile's mean colour there
const CARD_FAR_HEIGHT: f32 = 0.4;
// LOD-SNOWGRASS: the tuft a card of a coarse level draws: its width across the voxel (blocks, the x / z extent of the diagonal) and its height (blocks)
const CARD_COARSE_W: f32 = 1.2;
const CARD_COARSE_H: f32 = 1.0;
const CARD_FLATTEN: f32 = 0.7;

var<immediate> pc: Pc;

// the host's half of `parts/lod_fog.wgsl`
fn curve_pt(i: u32) -> vec2<f32> {
    let v = frame.curve[i / 2u];
    return select(v.xy, v.zw, (i & 1u) == 1u);
}
//#include "parts/lod_fog.wgsl"
//#include "parts/seam.wgsl"
//#include "parts/atmos.wgsl"

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uvb: vec2<f32>,
    @location(1) @interpolate(flat) word1: u32,
    @location(2) @interpolate(flat) face: u32,
    // (location 3: the per-vertex fog distance was here; the fog is per fragment now, `fog_dist`)
    @location(4) cpos: vec2<f32>,
    // the quad's size in blocks and the blocks a voxel spans (the level and the quad edges of the debug views)
    @location(5) @interpolate(flat) qd: vec3<f32>,
    // the camera-relative position of the fragment (the noise's world block)
    @location(6) rel: vec3<f32>,
    // LK-3: the quad's leaf depth - 1, and its minimum corner in world blocks along the face's two axes (the hashed alpha's world texels)
    @location(7) @interpolate(flat) leaf: u32,
    @location(8) @interpolate(flat) anchor: vec2<i32>,
    // LK-5: the quad's word 0 (its owner voxel x, y, z) and the section's side data offset
    @location(9) @interpolate(flat) qx: u32,
    @location(10) @interpolate(flat) side_off: u32,
    // LK-6: 0 a face, 1 the first plant card, 2 the second
    @location(11) @interpolate(flat) card: u32,
    // V2 thin dither: the section's role word (ROLE_CHILD | ROLE_FADE | ROLE_BIRTH, the two birth codes above them; 0 = no dither)
    @location(12) @interpolate(flat) role: u32,
    // LOD F3: 1 for a column quad (mc-lod colmesh.rs: flag bits 28 and 29 both set), the far levels' DH-style column boxes; 0 for every voxel quad
    @location(13) @interpolate(flat) colq: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @location(0) q: vec2<u32>) -> VsOut {
    return place(vi, q, pc.origin.xyz, pc.origin.w, pc.info.z, pc.info.w);
}

// The indirect path: `firstVertex` of the draw is the section's table slot * 16384 + its role word * 8 (cull.rs `first_vertex`: the V2 thin dither role and the two
// LOD-FIX-D birth codes, 11 bits), so the vertex index is slot * 16384 + role word * 8 + the corner (0..5).
@vertex
fn vs_indirect(@builtin(vertex_index) vi: u32, @location(0) q: vec2<u32>) -> VsOut {
    let slot = vi >> 14u;
    let h = slot * 17u;
    let o = vec3<i32>(bitcast<i32>(sections[h]), bitcast<i32>(sections[h + 1u]), bitcast<i32>(sections[h + 2u]));
    let origin = vec3<f32>(o - frame.cami.xyz) - frame.camf.xyz;
    let scale = f32(1u << (sections[h + 3u] & 15u));
    return place(vi & 7u, q, origin, scale, sections[h + 13u], (vi >> 3u) & 0x7FFu);
}

// V2 level morph (T1; docs/extensions/lod/MORPH.md; the CPU mirror is `lod/look.rs` `morph_weight`): how far a column top of this level has moved toward the top its
// parent level draws over it, 0..1, at the camera-relative horizontal position `h`. The cull switches a node of this level to its parent where the node is
// `ds = 2 * voxel / sel` blocks away (Euclidean, horizontal: `lod_cull.wgsl` `accepted`), so the weight is 1 from 0.7 ds of Chebyshev distance (every point a
// parent can be drawn at is beyond ds / sqrt(2)) and 0 up to frame.morph.z ds (no vertex beside finer land has moved). A linear ramp of the Chebyshev distance is
// affine along every quad edge (they are axis-aligned), so a long edge and the short edges beside it agree: no T-junction cracks. The guard keeps the weight 0
// within MORPH_GUARD0 blocks of the real chunks (level 0 must meet them block for block), 1 from MORPH_GUARD1.
const MORPH_END: f32 = 0.7;
const MORPH_GUARD0: f32 = 16.0;
const MORPH_GUARD1: f32 = 32.0;
fn morph_weight(h: vec2<f32>, scale: f32) -> f32 {
    if (frame.morph.w < 0.5 || scale >= frame.morph.y) {
        return 0.0;
    }
    let ds = 2.0 * scale / frame.morph.x;
    let band = clamp((max(abs(h.x), abs(h.y)) / ds - frame.morph.z) / (MORPH_END - frame.morph.z), 0.0, 1.0);
    let gap = max(max(frame.cover.x - h.x, h.x - frame.cover.z), max(frame.cover.y - h.y, h.y - frame.cover.w));
    let guard = clamp((gap - MORPH_GUARD0) / (MORPH_GUARD1 - MORPH_GUARD0), 0.0, 1.0);
    return min(band, guard);
}

// V2 thin dither (docs/extensions/lod/MORPH.md, "Thin dither"; the CPU mirror is `lod/look.rs` `dither_keep`, the roles come from `lod_cull.wgsl` / cull.rs
// `draw_role`). Where a node hands over to its parent, the cull draws both over a thin band in front of the switch distance ds: the child (ROLE_CHILD) keeps the
// pixels whose threshold is at least the weight w, the parent (ROLE_FADE) the others. w = 0 at frame.dither.y * ds (horizontal, Euclidean: the cull's metric) and
// 1 at ds, where every point of the parent node lies when the cull accepts it, so the switch itself shows nothing. The morph has moved the column tops onto the
// parent's by then (MORPH_END), so in practice the band is seen on walls, trunks and canopies only. The threshold: an 8 x 8 Bayer matrix over cells of the view
// direction (azimuth and elevation in world axes, frame.dither.z radians a cell, about a pixel). It is the same for every fragment of a pixel, so the two levels
// split the pixel exactly (no hole, no double surface), and it is fixed to the world's directions, so a pan or a head bob carries the pattern with the land
// instead of sliding the land through a screen-fixed pattern. Within MORPH_GUARD0 blocks of the real chunks w = 0: nothing changes at the seam.
const ROLE_CHILD: u32 = 1u;
const ROLE_FADE: u32 = 2u;
// LOD-FIX-D (birth fade, cull.rs `children_code`): a node group that has just become ready fades in over BIRTH_MS (400 ms) instead of appearing at once. The role word
// (11 bits, cull.rs `pack_role`) carries the role bits (0..2), the section's own birth code (bits 3..6: 15 = just born ... 0 = grown in) and the code of its children
// (bits 7..10). A newcomer (ROLE_CHILD with a stand-in, ROLE_BIRTH without one) keeps the pixels whose threshold is at least max(code_c / 15, the distance band's
// weight); the stand-in (ROLE_FADE) keeps the pixels below max(code_f / 15, the band's weight of its children): the same threshold on both sides, so the pair splits
// every pixel and the old node stays until the new one has grown in. A newcomer without a stand-in (ROLE_BIRTH) shows what is behind it in the other pixels.
const ROLE_BIRTH: u32 = 4u;

// the 8 x 8 ordered-dither threshold, in (0, 1) (terrain.wgsl `bayer8`)
fn dither_bayer8(p: vec2<u32>) -> f32 {
    var v = 0u;
    for (var i = 0u; i < 3u; i = i + 1u) {
        let xb = (p.x >> i) & 1u;
        let yb = (p.y >> i) & 1u;
        v = (v << 2u) | (((xb ^ yb) << 1u) | yb);
    }
    return (f32(v) + 0.5) * (1.0 / 64.0);
}

// the threshold of framebuffer position `pix` (the fragment's @builtin(position).xy): the Bayer value of the direction cell its view ray falls in
fn dither_threshold(pix: vec2<f32>) -> f32 {
    let d = frame.ray0.xyz + pix.x * frame.rayx.xyz + pix.y * frame.rayy.xyz;
    let a = vec2<f32>(atan2(d.x, d.z), atan2(d.y, length(d.xz)));
    let c = vec2<i32>(floor(a / frame.dither.z));
    return fract(dither_bayer8(vec2<u32>(bitcast<u32>(c.x) & 7u, bitcast<u32>(c.y) & 7u)) + frame.dither.w);
}

// the parent level's share of the band at the camera-relative horizontal position `h`; `scale` the blocks a voxel of the child level spans (look.rs `dither_band`)
fn dither_weight(h: vec2<f32>, scale: f32) -> f32 {
    // (V2-6: the band follows the Level Blend slider alone (not the Fade-In option, which is the birth fade); a start of 0 leaves the pattern to the birth fade)
    if (frame.dither.y <= 0.0) {
        return 0.0;
    }
    let ds = 2.0 * scale / frame.dither.x;
    // (V2-6: 1 - smoothstep(1, 1 / start, e) of the parent's error e = ds / d: no kink where the band begins or ends)
    let e = ds / max(length(h), 0.001);
    let s = clamp((e - 1.0) / (1.0 / frame.dither.y - 1.0), 0.0, 1.0);
    let band = 1.0 - s * s * (3.0 - 2.0 * s);
    let gap = max(max(frame.cover.x - h.x, h.x - frame.cover.z), max(frame.cover.y - h.y, h.y - frame.cover.w));
    let guard = clamp((gap - MORPH_GUARD0) / (MORPH_GUARD1 - MORPH_GUARD0), 0.0, 1.0);
    return min(band, guard);
}

// whether a fragment of a section drawn in `role` keeps its pixel; `scale` the blocks a voxel of the section's own level spans
fn dither_keep(word: u32, h: vec2<f32>, scale: f32, pix: vec2<f32>) -> bool {
    if (word == 0u) {
        return true;
    }
    let role = word & 7u;
    // (no pattern lanes while the cull marks roles: the hard switch, the fade copy never shows)
    if (frame.dither.z <= 0.0) {
        return (role & ROLE_FADE) == 0u;
    }
    let t = dither_threshold(pix);
    var keep = true;
    if ((role & (ROLE_CHILD | ROLE_BIRTH)) != 0u) {
        var w = f32((word >> 3u) & 15u) * (1.0 / 15.0);
        if ((role & ROLE_CHILD) != 0u) {
            w = max(w, dither_weight(h, scale));
        }
        keep = t >= w;
    }
    if ((role & ROLE_FADE) != 0u) {
        keep = keep && t < max(f32((word >> 7u) & 15u) * (1.0 / 15.0), dither_weight(h, 0.5 * scale));
    }
    return keep;
}

// LOD F3 (user 2026-11-26: hard swaps between column levels; `look.rs` `column_keep` is the CPU mirror): whether a fragment of a COLUMN quad drawn in `role` keeps its pixel.
// Between two column levels (a fade copy of level 4 and up has column children, a child of level 3 and up a column parent) there is no crossfade: the child is always drawn, the fade
// copy never. At level 3 a fade copy stands over voxel children (level 2): it keeps the dither pattern as a voxel quad does (the Level Blend crossfade stays there).
fn column_keep(word: u32, h: vec2<f32>, scale: f32, pix: vec2<f32>) -> bool {
    if (word == 0u) {
        return true;
    }
    let role = word & 7u;
    if ((role & ROLE_FADE) == 0u) {
        return true;
    }
    if (scale >= 16.0 || frame.dither.z <= 0.0) {
        return false;
    }
    let t = dither_threshold(pix);
    return t < max(f32((word >> 7u) & 15u) * (1.0 / 15.0), dither_weight(h, 0.5 * scale));
}

fn place(vi: u32, q: vec2<u32>, origin: vec3<f32>, scale: f32, side_off: u32, role: u32) -> VsOut {
    var corner_of = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let c = corner_of[vi];
    let raw_face = (q.x >> 25u) & 7u;
    let is_card = raw_face >= 6u;
    // (a card is a side face of its voxel as far as the tables go: face 2 / 3, the same sprite on every side)
    let face = select(raw_face, raw_face - 4u, is_card);
    // LOD F3 column quad (mc-lod colmesh.rs): the quad of a far column box. x, z the owner column, w the columns along the face, an up face has h columns along z and its height
    // A (10 bits: word 1 bits 24..32, word 0 bits 30..32) in `unit` blocks above the section's bottom, a side face spans from A (bottom) to B (top: word 0 bits 5..10 and 20..25).
    // Both are converted to voxel units of the section here (a voxel is `scale` blocks), so the corner math below is the voxel quad's.
    let colq = (q.x & 0x30000000u) == 0x30000000u;
    let x = f32(q.x & 31u);
    var y = f32((q.x >> 5u) & 31u);
    let z = f32((q.x >> 10u) & 31u);
    // (a card is 1 x 1: its w / h fields hold the jitter nibbles)
    let w = select(f32(((q.x >> 15u) & 31u) + 1u), 1.0, is_card);
    var h = select(f32(((q.x >> 20u) & 31u) + 1u), 1.0, is_card);
    if (colq) {
        let unit = max(1.0, scale * (1.0 / 16.0));
        let ca = f32((q.y >> 24u) | ((q.x >> 30u) << 8u));
        if (face == 1u) {
            y = ca * unit / scale - 1.0;
        } else {
            let cb = f32(((q.x >> 5u) & 31u) | (((q.x >> 20u) & 31u) << 5u));
            y = ca * unit / scale;
            h = (cb - ca) * unit / scale;
        }
    }
    var au_of = array<u32, 6>(0u, 0u, 0u, 0u, 2u, 2u);
    var av_of = array<u32, 6>(2u, 2u, 1u, 1u, 1u, 1u);
    var an_of = array<u32, 6>(1u, 1u, 2u, 2u, 0u, 0u);
    let au = au_of[face];
    let av = av_of[face];
    let an = an_of[face];
    let positive = (face & 1u) == 1u;
    // the corner order of mc-lod mesh.rs `quad_corners`: mirrored for +Y, -Z and +X so every face winds counter-clockwise from outside
    var cu: f32;
    var cv: f32;
    let flipped = face == 1u || face == 2u || face == 5u;
    if (flipped) {
        var fu = array<f32, 4>(0.0, 0.0, 1.0, 1.0);
        var fv = array<f32, 4>(0.0, 1.0, 1.0, 0.0);
        cu = fu[c];
        cv = fv[c];
    } else {
        var gu = array<f32, 4>(0.0, 1.0, 1.0, 0.0);
        var gv = array<f32, 4>(0.0, 0.0, 1.0, 1.0);
        cu = gu[c];
        cv = gv[c];
    }
    var p = array<f32, 3>(x, y, z);
    if (positive) {
        p[an] = p[an] + 1.0;
    }
    p[au] = p[au] + cu * w;
    p[av] = p[av] + cv * h;
    if (is_card) {
        // the diagonal from (0.05, 0.05) to (0.95, 0.95) (first card) or from (0.05, 0.95) to (0.95, 0.05) (second); the eye vector from the voxel's centre decides the side
        let centre = origin + vec3<f32>(x + 0.5, y + 0.5, z + 0.5) * scale;
        let second = raw_face == 7u;
        let n2 = select(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), second);
        let back = dot(n2, -centre.xz) < 0.0;
        let tt = 0.05 + 0.9 * select(cu, 1.0 - cu, back);
        // tall grass: vanilla's position jitter (nibbles x, z in the w / h fields, y in the biome field)
        var jx = 0.0;
        var jy = 0.0;
        var jz = 0.0;
        // LOD-SNOWGRASS: a card of a coarse level (1, 2) is a tuft of CARD_COARSE_W blocks across and one block high, standing at the base height (16ths of the voxel) in the
        // quad's biome byte, centred in its voxel, no jitter
        let coarse = scale > FAR_SCALE;
        if (!coarse && (q.y & 0xFFFFu) >> 4u == 31u) {
            jx = f32((q.x >> 15u) & 15u) * JITTER_XZ - 0.25;
            jz = f32((q.x >> 20u) & 15u) * JITTER_XZ - 0.25;
            jy = f32((q.y >> 24u) & 15u) * JITTER_Y - 0.2;
        }
        // lod-fix-e (far tall grass): toward the end of the plants' band a card sinks (its height shrinks to CARD_FAR_HEIGHT of a block at the band's end) so that no tall flat
        // shape stands over the ground tint that takes over; `card_height_scale` in look.rs is the same curve
        let card_t = select(0.0, smoothstep(frame.ao.y, frame.ao.z, max(abs(centre.x), abs(centre.z))), frame.ao.z > 0.0);
        let card_hs = 1.0 - (1.0 - CARD_FAR_HEIGHT) * card_t;
        if (coarse) {
            let u = select(cu, 1.0 - cu, back);
            let tc = 0.5 + (u - 0.5) * min(0.9, CARD_COARSE_W / scale);
            p[0] = x + tc;
            p[1] = y + f32(q.y >> 24u) / 16.0 + cv * card_hs * CARD_COARSE_H / scale;
            p[2] = z + select(tc, 1.0 - tc, second);
        } else {
            p[0] = x + tt + jx;
            p[1] = y + cv * card_hs + jy;
            p[2] = z + select(tt, 1.0 - tt, second) + jz;
        }
    }
    // GP-1 R1 / LK-1: a water surface (mc-lod mesh.rs FLAG_WATER_TOP) lies below the top of its voxel: at level 0 by 1/9 of a block, as vanilla's fluid
    // renderer has it; at a coarser level the mip keeps the fill height (16ths of the voxel, 0 = full) in the water's meta nibble. The top face, and the
    // top edge of the side faces.
    if (colq) {
        // (a column's water top, whole blocks in the plane, lies 1/9 of a block under its top as the real water does)
        if (frame.misc.w >= 0.5 && (face == 1u || (face >= 2u && cv > 0.5))) {
            p[1] = p[1] - 0.11111111 / scale;
        }
    } else if ((q.x & 0x10000000u) != 0u) {
        if (face == 1u || (face >= 2u && cv > 0.5)) {
            var drop = 0.11111111;
            if (scale > 1.5) {
                let m = q.y & 15u;
                drop = 1.0 - select(f32(m), 16.0, m == 0u) / 16.0;
            }
            p[1] = p[1] - drop;
            // seam fix: a coarse surface (the mip keeps the fill in 16ths of a voxel of 2^L blocks, so L2..L4 round the sea up to 63.0) snaps to the nearest block + 8/9, where real
            // water lies (mc-lod mesh.rs `snap_water_top`, which tests it); a full voxel (meta 0) keeps its top
            if (scale > 1.5 && (q.y & 15u) != 0u) {
                let wy = f32(frame.cami.y) + frame.camf.y + origin.y + p[1] * scale;
                p[1] = p[1] + ((round(wy - 0.8888889) + 0.8888889) - wy) / scale;
            }
        }
    }
    let mb = q.y >> 24u;
    // V2-4 surface-true tops (mc-lod surf.rs): word 0 bit 30 on an opaque quad says the biome byte is `drop << 4 | lift` in 16ths of a voxel: the top edge (the up face,
    // the top edge of the side faces) lies `drop` below the voxel's top, the bottom edge of a side face (a step wall between a lowered top and its taller neighbour)
    // `lift` above its floor. A skirt (marker 0xF8 and up, no bit 30) keeps its top edge `mb & 7` eighths low.
    var vy = cv * h;
    if (!is_card && (q.x & 0x70000000u) == 0x40000000u) {
        let drop = f32(mb >> 4u) / 16.0;
        let lift = f32(mb & 15u) / 16.0;
        if (face == 1u) {
            p[1] = p[1] - drop;
        } else if (face >= 2u) {
            if (cv > 0.5) {
                p[1] = p[1] - drop;
            } else {
                p[1] = p[1] + lift;
            }
            // (the texture is cropped to what is left of the face, not squashed into it: the far look stretches one texture per voxel face)
            vy = p[1] - y;
        }
    } else if (!is_card && (q.x & 0x70000000u) == 0u && mb >= 0xF8u && face >= 2u && cv > 0.5) {
        p[1] = p[1] - f32(mb & 7u) / 8.0;
    }
    // V2 level morph (mc-lod morph.rs; MC_LOD_MORPH=1 only since V2-4, which puts the coarse tops at the mean ground): the quad's biome byte. 0xF0 | rise: a face of a column top, its top (the up face, the top edge of the side faces) moves up
    // by rise * weight voxels, toward the parent level's top. 0xE0 | bottom << 2 | top: a morph wall, a side face above its owner voxel between two tops of the
    // same height that rise differently (no height while the weight is 0). Never a card, a water surface, a cut wall, a surface quad or a skirt (0xF8 and up).
    if (!is_card && (q.x & 0x70000000u) == 0u && mb >= 0xE0u && mb < 0xF8u) {
        let mw = morph_weight(origin.xz + vec2<f32>(p[0], p[2]) * scale, scale);
        if ((mb & 0xFCu) == 0xF0u) {
            if (face == 1u || (face >= 2u && cv > 0.5)) {
                p[1] = p[1] + f32(mb & 3u) * mw;
            }
        } else if ((mb & 0xF0u) == 0xE0u && face >= 2u) {
            p[1] = y + 1.0 + mw * f32(select((mb >> 2u) & 3u, mb & 3u, cv > 0.5));
        }
    }
    let rel = origin + vec3<f32>(p[0], p[1], p[2]) * scale;
    let eye = frame.mv * vec4<f32>(rel, 1.0);
    let cl = frame.proj * eye;
    var out: VsOut;
    // OpenGL clip space -> reverse-Z: depth = (1 - ndc_z) / 2
    out.clip = vec4<f32>(cl.x, cl.y, reverse_z_depth(frame.proj, eye, cl), cl.w);
    out.uvb = vec2<f32>(cu * w, vy) * scale;
    out.word1 = q.y;
    out.face = face;
    out.qd = vec3<f32>(w * scale, h * scale, scale);
    out.rel = rel;
    out.leaf = select(q.x >> 30u, 0u, colq);
    out.colq = select(0u, 1u, colq);
    out.qx = q.x;
    out.side_off = select(side_off, NO_SIDE, is_card);
    out.card = select(0u, raw_face - 5u, is_card);
    out.role = role;
    // LOD F3 hard swap (user 2026-11-26): a column level's fade copy (the parent standing in the band, or the ghost of a swap) is a column level too from level 4 up (its children
    // are columns): it is not drawn at all, the children take over at once (the fragment's `column_keep` does the same for the levels that dither)
    if (colq && (role & ROLE_FADE) != 0u && scale >= 16.0) {
        out.clip = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let w0 = vec3<i32>(round(origin + vec3<f32>(x, y, z) * scale + frame.camf.xyz)) + frame.cami.xyz;
    var wa = array<i32, 3>(w0.x, w0.y, w0.z);
    out.anchor = vec2<i32>(wa[au], wa[av]);
    // where the column test looks: the face nudged into its own voxel, so a face on a chunk boundary belongs to the chunk it is part of
    var wp = vec2<f32>(frame.cam.x + rel.x, frame.cam.z + rel.z) + frame.camf.xz;  // (frame.cam is the floored camera: rel is relative to the true one)
    let nudge = 0.25 * scale;
    if (is_card) {
        // (a card lies inside its voxel: no nudge)
    } else if (an == 0u) {
        wp.x = wp.x - select(-nudge, nudge, positive);
    } else if (an == 2u) {
        wp.y = wp.y - select(-nudge, nudge, positive);
    }
    out.cpos = wp;
    return out;
}

// LOD-SNOWGRASS: 0 for a snow top under SNOW_THIN0 pixels thick on the screen, 1 from SNOW_THIN1 (look.rs `snow_thin`)
fn snow_thin(thick: f32) -> f32 {
    return smoothstep(SNOW_THIN0, SNOW_THIN1, thick);
}

fn shade_of(face: u32) -> f32 {
    var shade = array<f32, 6>(0.5, 1.0, 0.8, 0.8, 0.6, 0.6);
    return shade[face];
}

fn lm_color(light: u32) -> vec3<f32> {
    let px = frame.lightmap[light / 4u][light % 4u];
    return vec3<f32>(f32((px >> 16u) & 255u), f32((px >> 8u) & 255u), f32(px & 255u)) / 255.0;
}

// LK-0 debug views (`MC_LOD_DEBUG=n`, see tools/scripts/lod_look_shots.py): 13 the plant cards in magenta, 1 level colour, 2 light only, 3 face id, 4 quad edges, 5 ambient occlusion (the raw
// factor, whatever the option says), 6 distance (blocks x 64 in red / green), 8 water tops only, 9 water sides only (both draw the normal colours), 11 the face id of faces without sky light (the rest grey), 12 the chunk grid with such faces red, 10 class and distance band
// of the metrics (magenta-blue with the class and band in green).
fn level_color(l: u32) -> vec3<f32> {
    var c = array<vec3<f32>, 8>(
        vec3<f32>(0.2, 0.8, 0.2), vec3<f32>(0.9, 0.9, 0.1), vec3<f32>(1.0, 0.5, 0.1), vec3<f32>(0.9, 0.1, 0.1),
        vec3<f32>(0.8, 0.2, 0.8), vec3<f32>(0.2, 0.4, 1.0), vec3<f32>(0.1, 0.9, 0.9), vec3<f32>(1.0, 1.0, 1.0));
    return c[min(l, 7u)];
}

fn face_color(f: u32) -> vec3<f32> {
    var c = array<vec3<f32>, 6>(
        vec3<f32>(0.4, 0.4, 0.4), vec3<f32>(0.2, 0.9, 0.2), vec3<f32>(0.9, 0.2, 0.2), vec3<f32>(0.2, 0.2, 0.9), vec3<f32>(0.9, 0.9, 0.2), vec3<f32>(0.2, 0.9, 0.9));
    return c[f];
}

// "lowbias32" (public domain): the cell hash of the noise
fn lowbias32(v: u32) -> u32 {
    var x = v;
    x = x ^ (x >> 16u);
    x = x * 0x7feb352du;
    x = x ^ (x >> 15u);
    x = x * 0x846ca68bu;
    x = x ^ (x >> 16u);
    return x;
}

fn hash4(c: vec3<i32>, s: u32) -> u32 {
    return lowbias32(bitcast<u32>(c.x) ^ lowbias32(bitcast<u32>(c.y) ^ lowbias32(bitcast<u32>(c.z) ^ lowbias32(s))));
}

// far-look slice: the factor of a voxel face's luminance variation (DH style): one of four steps (-1, -1/3, 1/3, 1) of `amp` drawn per voxel of the level (`vox` the
// voxel's world coordinates, `lvl` its level), weighted by `w`. The caller passes w = 0 at level 0. Mirrored by `look.rs` `far_variation`.
fn far_variation(vox: vec3<i32>, face: u32, lvl: u32, amp: f32, w: f32) -> f32 {
    let h = hash4(vox, face | 0x400u | (lvl << 12u));
    return 1.0 + amp * w * (f32(h >> 30u) * (2.0 / 3.0) - 1.0);
}

fn u01(h: u32) -> f32 {
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

// LK-3: the hashed-alpha threshold of a world texel (`tp`: world blocks along the face's axes times the tile's edge) at a mip `lod`: two levels of the hash are
// blended (a hole at one level does not pop into the next) and remapped (Wyman and McGuire 2017: the lerp of two uniforms is not uniform) so the threshold stays
// uniform on (0, 1) and the holes' fraction is the coverage. Mirrored by `look.rs` `hashed_threshold`.
fn hashed_threshold(plane: i32, face: u32, tp: vec2<f32>, lod: f32) -> f32 {
    let l = clamp(lod, 0.0, 20.0);
    let l0 = floor(l);
    let t = l - l0;
    let sh = u32(l0);
    let i0 = vec2<i32>(floor(tp));
    let a = u01(hash4(vec3<i32>(i0 >> vec2<u32>(sh), plane), face | 0x100u | (sh << 12u)));
    let b = u01(hash4(vec3<i32>(i0 >> vec2<u32>(sh + 1u), plane), face | 0x100u | ((sh + 1u) << 12u)));
    let x = mix(a, b, t);
    let s = max(min(t, 1.0 - t), 1e-4);
    var r = (x - 0.5 * s) / (1.0 - s);
    if (x < s) {
        r = x * x / (2.0 * s * (1.0 - s));
    } else if (x > 1.0 - s) {
        r = 1.0 - (1.0 - x) * (1.0 - x) / (2.0 * s * (1.0 - s));
    }
    return clamp(r, 1e-6, 1.0);
}

// the world block a fragment belongs to (exact far from the origin; the nudge puts a face on a block boundary into its owner)
fn world_block(in: VsOut) -> vec3<i32> {
    var n = array<vec3<f32>, 6>(vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(1.0, 0.0, 0.0));
    // (a card lies inside its voxel: no nudge)
    return vec3<i32>(floor(in.rel + frame.camf.xyz - n[in.face] * select(0.5, 0.0, in.card != 0u))) + frame.cami.xyz;
}

fn plane_of(blk: vec3<i32>, face: u32) -> i32 {
    if (face < 2u) {
        return blk.y;
    }
    if (face < 4u) {
        return blk.z;
    }
    return blk.x;
}

fn clip_org(k: u32) -> vec2<i32> {
    return vec2<i32>(bitcast<i32>(tint_clip[2u * k]), bitcast<i32>(tint_clip[2u * k + 1u]));
}

fn clip_texel(k: u32, kind: u32, t: vec2<i32>) -> vec4<f32> {
    let c = tint_clip[16u + (k * 3u + kind - 1u) * 65536u + u32(t.y & 255) * 256u + u32(t.x & 255)];
    return vec4<f32>(f32((c >> 16u) & 255u), f32((c >> 8u) & 255u), f32(c & 255u), f32(c >> 24u)) / 255.0;
}

// The tint of kind 1..3 (grass, foliage, water) at a fragment: `blk` the world block column, `rel` the camera-relative position, `lvl` the quad's level.
// (slice 5: the alpha of a grass texel is the column's plant cover, 1 for the other kinds)
fn clip_tint(blk: vec2<i32>, rel: vec2<f32>, kind: u32, lvl: u32) -> vec4<f32> {
    var k = min(lvl, CLIP_LEVELS - 1u);
    loop {
        let d = abs((blk >> vec2<u32>(k)) - (clip_org(k) + vec2<i32>(CLIP_EDGE / 2)));
        if (k >= CLIP_LEVELS - 1u || (d.x < CLIP_HALF_VALID && d.y < CLIP_HALF_VALID)) {
            break;
        }
        k += 1u;
    }
    let org = clip_org(k);
    if (k == 0u) {
        return clip_texel(0u, kind, blk);
    }
    // the position in texels from the window's origin (small numbers: the origin is subtracted in integers), the texel centres at +0.5
    let p = (rel + frame.camf.xz + vec2<f32>(frame.cami.xz - (org << vec2<u32>(k)))) / f32(1u << k) - vec2<f32>(0.5);
    let i0 = vec2<i32>(floor(p));
    let f = p - vec2<f32>(i0);
    let a = clamp(i0, vec2<i32>(0), vec2<i32>(CLIP_EDGE - 1));
    let b = clamp(i0 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(CLIP_EDGE - 1));
    let c00 = clip_texel(k, kind, org + a);
    let c10 = clip_texel(k, kind, org + vec2<i32>(b.x, a.y));
    let c01 = clip_texel(k, kind, org + vec2<i32>(a.x, b.y));
    let c11 = clip_texel(k, kind, org + b);
    return mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
}

fn occ_bit(base: u32, v: vec3<i32>) -> f32 {
    let c = clamp(v, vec3<i32>(-1), vec3<i32>(OCC_EDGE - 2));
    let i = u32((c.x + 1) + OCC_EDGE * ((c.z + 1) + OCC_EDGE * (c.y + 1)));
    return f32((side[base + 1u + (i >> 5u)] >> (i & 31u)) & 1u);
}

// vanilla's corner rule: the two side voxels s1, s2 and the diagonal c (1 = opaque): both sides solid darken as three
fn ao_corner(s1: f32, s2: f32, c: f32) -> f32 {
    return 1.0 - AO_STEP * (s1 + s2 + select(c, 1.0, s1 + s2 > 1.5));
}

// the gradient of one axis over a voxel of `s` blocks: vanilla's one-block-wide ramp at each edge, the middle flat (f in 0..1 over the voxel)
fn ao_ramp(f: f32, s: f32) -> f32 {
    return select(1.0 - min((1.0 - f) * s, 0.5), min(f * s, 0.5), f < 0.5);
}

fn unit_axis(a: u32) -> vec3<i32> {
    return vec3<i32>(i32(a == 0u), i32(a == 1u), i32(a == 2u));
}

// The occlusion factor of the fragment's voxel face, 1 when the section has no occupancy. `uvb / scale` is the position in voxel units from the quad's corner
// along the face's two axes (the same whichever way the corners are mirrored); the owner voxel is the quad's own plus that, and the layer in front of the face
// is one step along the normal.
fn ao_raw(in: VsOut) -> f32 {
    // (a cut wall or a skirt is hidden inside the ground: its front voxel is solid, no occlusion; a skirt: the biome byte 0xF8 and up, mc-lod `SKIRT_BIOME`; a morph wall
    // (0xE0..0xEF) stands above its owner voxel: none either; nor does a step wall of the surface-true tops, a surface quad with a lift: its front is the lower top's voxel)
    let surf_q = (in.qx & 0x70000000u) == 0x40000000u;
    let skirt_q = (in.qx & 0x70000000u) == 0u && (in.word1 >> 24u) >= 0xF8u;
    if (in.side_off == NO_SIDE || (side[in.side_off] & 1u) == 0u || (in.qx & 0x20000000u) != 0u || skirt_q || (surf_q && (in.word1 & 0x0F000000u) != 0u) || (!surf_q && ((in.word1 >> 24u) & 0xF0u) == 0xE0u)) {
        return 1.0;
    }
    var au_of = array<u32, 6>(0u, 0u, 0u, 0u, 2u, 2u);
    var av_of = array<u32, 6>(2u, 2u, 1u, 1u, 1u, 1u);
    var an_of = array<u32, 6>(1u, 1u, 2u, 2u, 0u, 0u);
    let au = au_of[in.face];
    let av = av_of[in.face];
    let an = an_of[in.face];
    let scale = in.qd.z;
    let wh = in.qd.xy / scale;
    let pu = clamp(in.uvb / scale, vec2<f32>(0.0), wh);
    let iu = min(floor(pu), wh - vec2<f32>(1.0));
    let fr = pu - iu;
    let eu = unit_axis(au);
    let ev = unit_axis(av);
    let en = unit_axis(an);
    let q0 = vec3<i32>(i32(in.qx & 31u), i32((in.qx >> 5u) & 31u), i32((in.qx >> 10u) & 31u));
    let positive = (in.face & 1u) == 1u;
    let front = q0 + eu * i32(iu.x) + ev * i32(iu.y) + en * select(-1, 1, positive);
    let b = in.side_off;
    let su0 = occ_bit(b, front - eu);
    let su1 = occ_bit(b, front + eu);
    let sv0 = occ_bit(b, front - ev);
    let sv1 = occ_bit(b, front + ev);
    let c00 = ao_corner(su0, sv0, occ_bit(b, front - eu - ev));
    let c10 = ao_corner(su1, sv0, occ_bit(b, front + eu - ev));
    let c01 = ao_corner(su0, sv1, occ_bit(b, front - eu + ev));
    let c11 = ao_corner(su1, sv1, occ_bit(b, front + eu + ev));
    let u2 = ao_ramp(fr.x, scale);
    let v2 = ao_ramp(fr.y, scale);
    return mix(mix(c00, c10, u2), mix(c01, c11, u2), v2);
}

// V2-5 (shading bricks, the near levels): the light plane after the occupancy in a section's side data (flags bit 1; `lod/mod.rs` SIDE_FLAG_LIGHT): the light of every cell of the
// occupancy cube, one byte (sky << 4 | block, four to a word), 0xFF where there is none (a cell that blocks light, one in a section the mesher does not have). The fragment
// lights its voxel face as the real chunks do: each corner of the face is the mean of the four cells of the layer in front of it (a cell that is no light counts as the cell in
// front, so does the diagonal one when both beside it are none), the corners interpolate over the face as the AO's do, and the lightmap is read at the fractional sky / block
// level (vanilla's lightmap texture is linear). mc-lod `plane_face_light` is the CPU mirror. Water, the cards, the skirts and the walls take the quad's light.
const LIGHT_BASE: u32 = 1230u;
const LIGHT_NONE: u32 = 255u;

fn side_light(base: u32, v: vec3<i32>) -> u32 {
    let c = clamp(v, vec3<i32>(-1), vec3<i32>(OCC_EDGE - 2));
    let i = u32((c.x + 1) + OCC_EDGE * ((c.z + 1) + OCC_EDGE * (c.y + 1)));
    return (side[base + LIGHT_BASE + (i >> 2u)] >> ((i & 3u) * 8u)) & 255u;
}

fn light_corner(a: u32, b: u32, d: u32, lf: u32) -> vec2<f32> {
    let aa = select(a, lf, a == LIGHT_NONE);
    let bb = select(b, lf, b == LIGHT_NONE);
    let dd = select(d, lf, (a == LIGHT_NONE && b == LIGHT_NONE) || d == LIGHT_NONE);
    return 0.25 * vec2<f32>(f32((lf >> 4u) + (aa >> 4u) + (bb >> 4u) + (dd >> 4u)), f32((lf & 15u) + (aa & 15u) + (bb & 15u) + (dd & 15u)));
}

// (sky, block, 1) of the fragment's face, or zero when the quad has no light plane or is none of the faces that take it
fn smooth_light_field(in: VsOut) -> vec3<f32> {
    let surf_q = (in.qx & 0x70000000u) == 0x40000000u;
    let skirt_q = (in.qx & 0x70000000u) == 0u && (in.word1 >> 24u) >= 0xF8u;
    if (in.side_off == NO_SIDE || (side[in.side_off] & 2u) == 0u || (in.qx & 0x20000000u) != 0u || skirt_q || (surf_q && (in.word1 & 0x0F000000u) != 0u) || (!surf_q && ((in.word1 >> 24u) & 0xF0u) == 0xE0u)) {
        return vec3<f32>(0.0);
    }
    var au_of = array<u32, 6>(0u, 0u, 0u, 0u, 2u, 2u);
    var av_of = array<u32, 6>(2u, 2u, 1u, 1u, 1u, 1u);
    var an_of = array<u32, 6>(1u, 1u, 2u, 2u, 0u, 0u);
    let scale = in.qd.z;
    let wh = in.qd.xy / scale;
    let pu = clamp(in.uvb / scale, vec2<f32>(0.0), wh);
    let iu = min(floor(pu), wh - vec2<f32>(1.0));
    let fr = pu - iu;
    let eu = unit_axis(au_of[in.face]);
    let ev = unit_axis(av_of[in.face]);
    let en = unit_axis(an_of[in.face]);
    let q0 = vec3<i32>(i32(in.qx & 31u), i32((in.qx >> 5u) & 31u), i32((in.qx >> 10u) & 31u));
    let positive = (in.face & 1u) == 1u;
    let front = q0 + eu * i32(iu.x) + ev * i32(iu.y) + en * select(-1, 1, positive);
    let b = in.side_off;
    let lf = side_light(b, front);
    if (lf == LIGHT_NONE) {
        return vec3<f32>(0.0);
    }
    let u0 = side_light(b, front - eu);
    let u1 = side_light(b, front + eu);
    let v0 = side_light(b, front - ev);
    let v1 = side_light(b, front + ev);
    let c00 = light_corner(u0, v0, side_light(b, front - eu - ev), lf);
    let c10 = light_corner(u1, v0, side_light(b, front + eu - ev), lf);
    let c01 = light_corner(u0, v1, side_light(b, front - eu + ev), lf);
    let c11 = light_corner(u1, v1, side_light(b, front + eu + ev), lf);
    let u2 = ao_ramp(fr.x, scale);
    let v2 = ao_ramp(fr.y, scale);
    return vec3<f32>(mix(mix(c00, c10, u2), mix(c01, c11, u2), v2), 1.0);
}

// the lightmap at a fractional (sky, block) level: vanilla's smooth-lit vertices interpolate the lightmap coordinates and the texture is linear
fn lm_smooth(sb: vec2<f32>) -> vec3<f32> {
    let s = clamp(sb.x, 0.0, 15.0);
    let k = clamp(sb.y, 0.0, 15.0);
    let s0 = u32(floor(s));
    let k0 = u32(floor(k));
    let s1 = min(s0 + 1u, 15u);
    let k1 = min(k0 + 1u, 15u);
    let fs = s - floor(s);
    let fk = k - floor(k);
    return mix(mix(lm_color(s0 * 16u + k0), lm_color(s0 * 16u + k1), fk), mix(lm_color(s1 * 16u + k0), lm_color(s1 * 16u + k1), fk), fs);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return frag(in, false);
}

// the same with multisampling: the foliage's coverage leaves as the fragment's alpha (the pipeline has alpha-to-coverage on)
@fragment
fn fs_a2c(in: VsOut) -> @location(0) vec4<f32> {
    return frag(in, true);
}

// whether the exact renderer draws the chunk column at world block (x, z): the cover mask
fn column_masked(pos: vec2<f32>) -> bool {
    let edge = frame.win.z;
    let cx = i32(floor(pos.x / 16.0)) - frame.win.x;
    let cz = i32(floor(pos.y / 16.0)) - frame.win.y;
    if (cx >= 0 && cx < edge && cz >= 0 && cz < edge) {
        let idx = u32(cz * edge + cx);
        let word = frame.mask[idx >> 7u][(idx >> 5u) & 3u];
        return ((word >> (idx & 31u)) & 1u) != 0u;
    }
    return false;
}

// seam fix: the fog distance of the fragment, exact per pixel (radial: the length of the camera-relative position; else the depth along the view axis, the third
// row of the model view). A per-vertex value interpolated over a quad of up to 32 voxels x 2^L blocks is not linear in the distance: rectangular haze patches.
fn fog_dist(rel: vec3<f32>) -> f32 {
    if (frame.misc.x != 0.0) {
        return length(rel);
    }
    return abs(dot(vec3<f32>(frame.mv[0].z, frame.mv[1].z, frame.mv[2].z), rel) + frame.mv[3].z);
}

// LOD-HAZE: the share of the fog colour mixed in: strength * t^2 with t = the distance beyond the real terrain's edge over the span from that edge to the fog's end
// (`look.rs` `haze_amount` is the reference: zero at the edge, rising to the strength at the fog's end, monotonic). Without a real edge (no seam rect) the edge is the camera.
fn haze_amount(in: VsOut) -> f32 {
    var beyond = fog_dist(in.rel);
    var radius = 0.0;
    if (frame.seam.z > frame.seam.x) {
        let d = min(min(in.cpos.x - frame.seam.x, frame.seam.z - in.cpos.x), min(in.cpos.y - frame.seam.y, frame.seam.w - in.cpos.y));
        beyond = max(-d, 0.0);
        radius = 0.5 * (frame.seam.z - frame.seam.x);
    }
    let t = clamp(beyond / max(frame.fog.z - radius, 1.0), 0.0, 1.0);
    return frame.ray0.w * t * t;
}

// seam fix (hairline): the LOD overlaps the exact renderer's chunks by COVER_BAND blocks on every edge of the covered area. The exact renderer's side faces and the LOD's
// ground meet on the chunk plane, and at a grazing angle the rasterizer's rounding of the two edges leaves a gap one or two pixels wide through which the LOD's solid
// faces show (a black hairline). A fragment is cut only where the column is covered at its position and at the band's distance on each side (the 0.5 block shift that
// used to hide it on the -X / -Z edges is gone); the extra fetches happen only within the band of a chunk plane.
const COVER_BAND: f32 = 0.05;
fn column_cut(pos: vec2<f32>) -> bool {
    if (!column_masked(pos)) {
        return false;
    }
    let f = pos - 16.0 * floor(pos / 16.0);
    let o = vec2<f32>(
        select(select(0.0, COVER_BAND, f.x > 16.0 - COVER_BAND), -COVER_BAND, f.x < COVER_BAND),
        select(select(0.0, COVER_BAND, f.y > 16.0 - COVER_BAND), -COVER_BAND, f.y < COVER_BAND));
    if (o.x != 0.0 && !column_masked(pos + vec2<f32>(o.x, 0.0))) {
        return false;
    }
    if (o.y != 0.0 && !column_masked(pos + vec2<f32>(0.0, o.y))) {
        return false;
    }
    return o.x == 0.0 || o.y == 0.0 || column_masked(pos + o);
}

// lod-look-2 (the black dashes on open water at the real / LOD ring): the real renderer's water at the outer edge of the loaded chunks sits up to 0.19 block under the
// LOD's 62.889 at the chunk corners (its corner heights count the missing chunk's air, `getLiquidHeight`). A ray that enters the cut LOD water above that low edge and
// leaves the covered area under the LOD's surface sees the LOD sea floor through the open cut: one black pixel at each chunk corner of the ring. The LOD water top
// therefore stays over the last stretch of covered columns beside an uncovered one, as far in as the step needs at the ray's angle (the step over tan(elevation), at most
// WATER_BAND_MAX blocks): that is a band of about WATER_STEP blocks of height on screen at any distance (a fraction of a pixel), not a visible line.
const WATER_STEP: f32 = 0.25;
const WATER_BAND_MAX: f32 = 8.0;
fn water_overlap(pos: vec2<f32>, rel: vec3<f32>) -> bool {
    let w = clamp(WATER_STEP * length(rel.xz) / max(abs(rel.y), 0.25), 0.1, WATER_BAND_MAX);
    let f = pos - 16.0 * floor(pos / 16.0);
    // (only within w of a chunk plane can the neighbouring column be another one)
    let near_x = f.x < w || f.x > 16.0 - w;
    let near_z = f.y < w || f.y > 16.0 - w;
    if (near_x && (!column_masked(pos + vec2<f32>(w, 0.0)) || !column_masked(pos - vec2<f32>(w, 0.0)))) {
        return true;
    }
    return near_z && (!column_masked(pos + vec2<f32>(0.0, w)) || !column_masked(pos - vec2<f32>(0.0, w)));
}

fn frag(in: VsOut, msaa: bool) -> vec4<f32> {
    // (derivatives first: the discards below make the flow non-uniform)
    let dx = dpdx(in.uvb);
    let dy = dpdy(in.uvb);
    let edge = frame.win.z;
    // LOD-SEAM-WATER: the share of the water's alpha this fragment keeps (1 = all); under real columns it ramps 1 -> 0 over the SEAM_WATER_BAND blocks inside the real terrain's edge
    var water_k = 1.0;
    if (column_cut(in.cpos)) {
        // (only a water top stays under a real column; the real water's own alpha ramps the other way, terrain.wgsl)
        if (frame.misc.w < 0.5 || in.face != 1u) {
            discard;
        }
        var kept = false;
        if (frame.seam.z > frame.seam.x) {
            let d = min(min(in.cpos.x - frame.seam.x, frame.seam.z - in.cpos.x), min(in.cpos.y - frame.seam.y, frame.seam.w - in.cpos.y));
            if (d < SEAM_WATER_BAND) {
                kept = true;
                water_k = seam_water_weight(d);
            }
        }
        // (a column beside a hole inside the covered area, not at its edge: the thin overlap that keeps the sea floor from showing through the cut)
        if (!kept && !water_overlap(in.cpos, in.rel)) {
            discard;
        }
    }
    // V2 thin dither: the pixels of the level band that the other level of the pair owns
    if (in.colq != 0u) {
        if (!column_keep(in.role, in.rel.xz, in.qd.z, in.clip.xy)) {
            discard;
        }
    } else if (!dither_keep(in.role, in.rel.xz, in.qd.z, in.clip.xy)) {
        discard;
    }
    // seam fix: a cut wall (mc-lod mesh.rs FLAG_CUT) closes the open cut of the cover mask: drawn only where the column in front of it is real terrain
    // (a column quad's cut wall is flagged in its light byte instead: bits 28 and 29 of word 0 mark the column quad itself)
    if (select((in.qx & 0x20000000u) != 0u, ((in.word1 >> 16u) & 1u) != 0u, in.colq != 0u)) {
        var dir = vec2<f32>(0.0);
        if (in.face == 2u) {
            dir.y = -1.0;
        } else if (in.face == 3u) {
            dir.y = 1.0;
        } else if (in.face == 4u) {
            dir.x = -1.0;
        } else {
            dir.x = 1.0;
        }
        if (!column_masked(in.cpos + dir * (0.5 * in.qd.z))) {
            discard;
        }
    }
    let state = in.word1 & 65535u;
    // (a column quad's block light nibble holds its cut / skirt flags, its top byte a height: sky light only, no biome)
    let light = select((in.word1 >> 16u) & 255u, (in.word1 >> 16u) & 0xF0u, in.colq != 0u);
    // (a skirt's biome byte is its marker, not a biome; so are the level morph's bytes, 0xE0..0xF3)
    let biome = select(in.word1 >> 24u, 0u, (in.word1 >> 24u) >= 0xE0u || (in.qx & 0x40000000u) != 0u || in.colq != 0u);
    let e = faces[state * 6u + in.face];
    let tile = tiles[e & 65535u];
    let kind = (e >> 16u) & 7u;
    let dbg = u32(frame.cami.w);
    if (dbg != 0u) {
        let water_layer = frame.misc.w >= 0.5;
        if (dbg == 8u && water_layer && in.face != 1u) {
            discard;
        }
        if (dbg == 9u && water_layer && in.face == 1u) {
            discard;
        }
        if (dbg == 13u && in.card != 0u) {
            // the plant cards in magenta, the rest as it is (LOD-SNOWGRASS)
            return vec4<f32>(1.0, 0.0, 1.0, 1.0);
        }
        if (dbg == 1u) {
            return vec4<f32>(level_color(u32(round(log2(in.qd.z)))) * shade_of(in.face), 1.0);
        }
        if (dbg == 2u) {
            return vec4<f32>(lm_color(light) * shade_of(in.face), 1.0);
        }
        if (dbg == 3u) {
            return vec4<f32>(face_color(in.face), 1.0);
        }
        if (dbg == 4u) {
            let e2 = min(min(in.uvb.x, in.qd.x - in.uvb.x), min(in.uvb.y, in.qd.y - in.uvb.y));
            let px = max(max(abs(dx.x) + abs(dy.x), abs(dx.y) + abs(dy.y)), 1e-6);
            let on_edge = e2 < px;
            return vec4<f32>(select(level_color(u32(round(log2(in.qd.z)))) * shade_of(in.face), vec3<f32>(0.0), on_edge), 1.0);
        }
        if (dbg == 5u) {
            return vec4<f32>(vec3<f32>(ao_raw(in)), 1.0);
        }
        if (dbg == 6u) {
            let v = u32(clamp(fog_dist(in.rel), 0.0, 1023.0) * 64.0);
            return vec4<f32>(f32(v >> 8u) / 255.0, f32(v & 255u) / 255.0, 0.0, 1.0);
        }
        if (dbg == 11u) {
            // faces whose light has no sky (the face colour), the rest grey: the dark streaks of the first baseline
            return vec4<f32>(select(vec3<f32>(0.5), face_color(in.face), (light >> 4u) == 0u), 1.0);
        }
        if (dbg == 12u) {
            // the chunk grid (a checker of 16 x 16 block columns), faces without sky light red
            let c = floor(in.cpos / 16.0);
            let chk = f32((i32(c.x) + i32(c.y)) & 1);
            return vec4<f32>(select(vec3<f32>(0.3 + 0.4 * chk) * shade_of(in.face), vec3<f32>(1.0, 0.0, 0.0), (light >> 4u) == 0u), 1.0);
        }
        if (dbg == 13u) {
            // lod-water rig: the water tint of the column from the tint clipmap, flat (water tops; everything else grey)
            if (kind == 3u && in.face == 1u) {
                return vec4<f32>(clip_tint(world_block(in).xz, in.rel.xz, 3u, u32(round(log2(in.qd.z)))).rgb, 1.0);
            }
            return vec4<f32>(vec3<f32>(0.25), 1.0);
        }
        if (dbg == 10u) {
            var cls = 0u;
            if (water_layer) {
                cls = 2u;
            } else if (kind == 2u || kind == 4u || kind == 5u || (tile.w & 1u) != 0u) {
                cls = 1u;
            }
            var band = 3u;
            if (fog_dist(in.rel) < 128.0) {
                band = 0u;
            } else if (fog_dist(in.rel) < 256.0) {
                band = 1u;
            } else if (fog_dist(in.rel) < 512.0) {
                band = 2u;
            }
            return vec4<f32>(1.0, f32(20u * (cls * 4u + band)) / 255.0, 1.0, 1.0);
        }
    }
    let edge_texels = f32(tile.y & 65535u);
    let avg = unpack4x8unorm(tile.z);
    let cut_out = (tile.w & 1u) != 0u;
    let is_card = in.card != 0u;
    // LK-6: a plant card's cut-out goes through the foliage path as one layer, weighted by its distance (hashed: the holes sit still)
    let foliage = cut_out && ((tile.w & 4u) != 0u || is_card) && edge_texels > 0.5;
    var card_w = 1.0;
    if (is_card) {
        card_w = 1.0 - smoothstep(frame.ao.y, frame.ao.z, max(abs(in.rel.x), abs(in.rel.z)));
    }
    var col = avg;
    // lod-colours: the overlay of a grass block's side (kind 6, `lod_tables.rs` TINT_GRASS_SIDE; its tile index in the high bits of the tile's word 1), drawn tinted over the side
    var ov = vec4<f32>(0.0);
    let ov_layer = i32(tile.y >> 16u);
    let has_ov = kind == 6u && ov_layer > 0;
    var alpha_ref = frame.misc.y;
    var leaf_hashed = false;
    // (PT22-SHADE: the coverage an opaque open leaf stands for, the share of its pixels the holes would have left; its snow cap is scaled by it)
    var open_cov = 1.0;
    var leaf_a = 1.0;
    if (edge_texels > 0.5) {
        // PT22-WATER (user 2026-11-26, "16x16 water tiled at every distance but still far away"): the tiles of water and ice (flag bit 3) repeat once per BLOCK at every level (UV in
        // blocks, the gradients in blocks: the mips average the tile by themselves far away, so a coarse stand-in beside level 0 shows the same tile), never stretched over a voxel
        // and never the flat mean; from level 3 on (FLAT_SCALE) the water's still copy (the tile index + 1 in the flag bits 8..) stands in for the animated layer.
        let world_tile = (tile.w & 8u) != 0u;
        var layer = i32(tile.x);
        if (world_tile && in.qd.z >= FLAT_SCALE && (tile.w >> 8u) != 0u) {
            layer = i32(tile.w >> 8u) - 1;
        }
        // far-look slice: from level 1 on the tile is stretched once over each voxel face (UV in voxels), its gradients scale with it (the mip matches the screen size)
        let far = in.qd.z > FAR_SCALE && !world_tile;
        let vs = select(1.0, 1.0 / in.qd.z, far);
        var uvw = in.uvb * vs;
        var gx = dx * vs;
        var gy = dy * vs;
        if (in.face >= 2u) {
            // (side faces: the texture's top is up)
            uvw.y = -uvw.y;
            gx.y = -gx.y;
            gy.y = -gy.y;
        }
        // blocks a pixel spans along the longer and the shorter axis of its footprint; texels a pixel spans
        let g = max(length(gx), length(gy));
        let rate = g * edge_texels;
        let mips = frame.look.x >= 0.5;
        // slice 5 (texture filter match): with the terrain on vanilla's point sampling, the LOD point-samples too in the stretch beyond it (the seam and the plants' band), else by the rate
        let near_point = frame.ao.w > 0.0 && max(abs(in.rel.x), abs(in.rel.z)) < frame.ao.w && !far && rate <= TEXEL_RATE_MAX;
        // (a far leaf face is always filtered: its holes are not cut, the coverage darkens it; a leaf's holes are cut per texel only while a texel is a pixel or more)
        let tier_limit = select(frame.look.z, min(frame.look.z, TEXEL_RATE_MAX), foliage);
        let tier_a = (rate <= tier_limit || near_point) && !mips && !(far && foliage);
        let bias = select(frame.look.w, 1.0, mips);
        if (tier_a) {
            col = textureSampleLevel(tile_tex, s_point, uvw, layer, 0.0);
            if (has_ov) {
                ov = textureSampleLevel(tile_tex, s_point, uvw, ov_layer, 0.0);
            }
        } else {
            col = textureSampleGrad(tile_tex, s_tri, uvw, layer, gx * bias, gy * bias);
            if (has_ov) {
                ov = textureSampleGrad(tile_tex, s_tri, uvw, ov_layer, gx * bias, gy * bias);
            }
            // the coverage of a cut-out tile is a fraction here: the half of it is the test (the foliage has its own: LK-3, below)
            if (cut_out && !foliage) {
                alpha_ref = 0.5;
            }
        }
        // (user 2026-11-25, LOD like Distant Horizons / Voxy: a big voxel never shows the block's texture stretched over its face: the tile's mean colour, the per-face variation
        // of `far_variation` on top; the same colour the far mips of the tile give, so the voxel does not change when it shrinks)
        if (in.qd.z >= FLAT_SCALE && !world_tile) {
            col = avg;
            if (has_ov) {
                // (a grass side's overlay: its smallest mip, the mean of the tile)
                ov = textureLoad(tile_tex, vec2<i32>(0, 0), ov_layer, i32(firstLeadingBit(textureDimensions(tile_tex).x)));
            }
        }
        // (no grain at any level: far-look slice)
        let dims = textureDimensions(tile_tex);
        let lg = firstLeadingBit(dims.x);
        var blk = vec3<i32>(0);
        // (LOD-SNOWGRASS: a coarse card is never a far leaf: it keeps its holes)
        let open_leaf = foliage && (in.qd.z <= LEAF_OPEN_SCALE || is_card);
        // (an open leaf whose texel is under a pixel takes the opaque far-leaf path too: its holes would only shimmer; a card keeps them)
        let opaque_leaf = foliage && ((far && !open_leaf) || (open_leaf && !is_card && rate > TEXEL_RATE_MAX));
        if (foliage && !opaque_leaf) {
            blk = world_block(in);
        }
        if (opaque_leaf) {
            // far leaves (user 2026-11-18): opaque, the filtered colour shaded by what the holes show (frame.cam.w) and by the voxel's fill quartile; no hashed holes
            let fq = f32((in.word1 >> 2u) & 3u);
            // (an open leaf of levels 0 .. 2 starts from the tile's mean colour: its filtered texels still hold the holes' black at these rates, which would only speckle)
            let lc = select(col, avg, open_leaf);
            if (open_leaf) {
                open_cov = lc.a;
            }
            col = vec4<f32>(lc.rgb * mix(mix(frame.cam.w, 1.0, FAR_LEAF_HOLE_EASE), 1.0, lc.a) * (1.0 - FAR_LEAF_FILL_DARK * fq), 1.0);
        } else if (foliage) {
            // the layers of leaves this face stands for: the quad's depth in voxels of `sc` blocks, thinned by the fill quartile of a coarse voxel
            let sc = in.qd.z;
            var fill = 1.0;
            if (sc > 1.5) {
                fill = 1.0 - f32((in.word1 >> 2u) & 3u) * 0.25;
            }
            // (levels 0 .. 2: the field counts the leaves behind the last drawn layer, 0 = none; the plain shell: depth - 1)
            let behind = select(f32(in.leaf + 1u), f32(in.leaf), open_leaf);
            let layers = select(min(1.0 + frame.camf.w * behind * sc * fill, LEAF_LAYERS_MAX), 1.0, is_card);
            let tp = (vec2<f32>(in.anchor) + in.uvb) * edge_texels;
            let plane = plane_of(blk, in.face);
            if (tier_a) {
                if (is_card && card_w < 1.0) {
                    // (the card's fade at the end of the plant band: a hashed cut per world texel, it sits still)
                    if (u01(hash4(vec3<i32>(vec2<i32>(floor(tp)), plane), in.face | 0x300u)) >= card_w) {
                        discard;
                    }
                }
                if (col.a <= alpha_ref) {
                    // a hole of the point-sampled texture: the leaves behind it (mean colour, a little darker) with the chance the deeper layers cover the texel
                    let top = textureLoad(tile_tex, vec2<i32>(0, 0), layer, i32(lg));
                    let r = u01(hash4(vec3<i32>(vec2<i32>(floor(tp)), plane), in.face | 0x200u));
                    if (layers <= 1.0 || r >= 1.0 - pow(1.0 - top.a, layers - 1.0)) {
                        discard;
                    }
                    col = vec4<f32>(top.rgb * LEAF_BEHIND_SHADE, 1.0);
                }
            } else {
                leaf_a = (1.0 - pow(1.0 - col.a, layers)) * card_w;
                leaf_hashed = true;
                if (!msaa && leaf_a <= hashed_threshold(plane, in.face, tp, log2(max(rate * bias, 1.0)))) {
                    discard;
                }
                // (the part of the footprint the front leaves do not cover shows leaves deeper in, in shade: frame.cam.w, 1 = no shade)
                col = vec4<f32>(col.rgb * select(mix(frame.cam.w, 1.0, col.a), 1.0, is_card), 1.0);
            }
        }
    }
    if (is_card && frame.ao.z > 0.0) {
        // lod-fix-e: the card's blades lose contrast toward the tile's mean colour as the ground's plant-cover tint takes over (the same smoothstep), so the far field reads as one tone
        let cw = smoothstep(frame.ao.y, frame.ao.z, max(abs(in.rel.x), abs(in.rel.z)));
        col = vec4<f32>(mix(col.rgb, avg.rgb, cw * CARD_FLATTEN), col.a);
    }
    // the tint (kinds 1..3 from the clipmap, the others from the biome table)
    var tint_rgb = vec3<f32>(1.0);
    if (kind == 6u) {
        // a grass side: the overlay (a grey-green strip with its own alpha) takes the column's grass tint over the untinted side, as the real renderer's second quad does
        if (has_ov) {
            let ct = clip_tint(world_block(in).xz, in.rel.xz, 1u, u32(round(log2(in.qd.z))));
            col = vec4<f32>(mix(col.rgb, ov.rgb * ct.rgb, ov.a), col.a);
        }
    } else if (kind >= 1u && kind <= 3u) {
        let blk = world_block(in);
        let ct = clip_tint(blk.xz, in.rel.xz, kind, u32(round(log2(in.qd.z))));
        tint_rgb = ct.rgb;
        if (kind == 1u && in.face == 1u && frame.ao.z > 0.0 && frame.misc.w < 0.5) {
            // slice 5: past the plants' band the grass top takes the tall grass' colour by the column's plant cover (complementary to the cards' fade)
            let tw = smoothstep(frame.ao.y, frame.ao.z, max(abs(in.rel.x), abs(in.rel.z)));
            let plant = unpack4x8unorm(tiles[faces[PLANT_STATE * 6u + 2u] & 65535u].z).rgb * ct.rgb;
            col = vec4<f32>(mix(col.rgb * ct.rgb, plant, ct.a * tw), col.a);
            tint_rgb = vec3<f32>(1.0);
        }
    } else if (kind != 0u) {
        let t = tints[biome * 8u + kind];
        tint_rgb = vec3<f32>(f32((t >> 16u) & 255u), f32((t >> 8u) & 255u), f32(t & 255u)) / 255.0;
    }
    let water_pass = frame.misc.w >= 0.5;
    var snow_amt = 0.0;
    if (!water_pass) {
        col = vec4<f32>(col.rgb * tint_rgb, col.a);
        // far-look slice: the subtle per-voxel luminance variation of the far levels (a voxel under VAR_PX0 pixels shows none: it would only shimmer)
        if (in.qd.z > FAR_SCALE && frame.look.y > 0.0 && in.card == 0u && in.colq == 0u) {
            let wv = smoothstep(VAR_PX0, VAR_PX1, in.qd.z / max(max(length(dx), length(dy)), 1e-6));
            if (wv > 0.0) {
                let lvl = u32(round(log2(in.qd.z)));
                col = vec4<f32>(col.rgb * far_variation(world_block(in) >> vec3<u32>(lvl), in.face, lvl, frame.look.y, wv), col.a);
            }
        }
        // LOD-SNOWGRASS: the thickness of this voxel's top on the screen, in pixels: the blocks a pixel spans square to the face (the smaller gradient), the voxel's size times the
        // sine of the elevation of the view of it; `snow_thin` is 0 under SNOW_THIN0 pixels and 1 from SNOW_THIN1
        let thick = in.qd.z * abs(in.rel.y) / max(length(in.rel), 1e-3) / max(min(length(dx), length(dy)), 1e-6);
        let thin = snow_thin(thick);
        // (the extent of the merged top quad toward the camera: the drawn surface; the ground's tops are not dimmed any more, only the canopy caps below)
        let dir_h = normalize(in.rel.xz + vec2<f32>(1e-6, 0.0));
        let top_ext = abs(dir_h.x) * in.qd.x + abs(dir_h.y) * in.qd.y;
        let thick_quad = top_ext * abs(in.rel.y) / max(length(in.rel), 1e-3) / max(min(length(dx), length(dy)), 1e-6);
        // snow on far canopies (lod-look-2, user 2026-11-18: far snowy trees white, near a frosted top): a leaf voxel of two blocks or more in a cold biome. The quads carry no
        // biome (lod-fix3 H1): the cold flag is the alpha of the column's texel in the foliage layer of the tint clipmap (lod_tint.rs), whatever the leaves' own tint kind.
        // The TOP goes to a flat clean white as the voxel shrinks under a few pixels (no texture or luminance term is left in it: nothing to speckle), near it keeps a frost over
        // the leaf texture (SNOW_CAP_NEAR); the SIDES stay the leaf's own dark green, only lightened toward a snowy green (SNOW_SIDE_MIX) with no lift of their face shade, so the
        // white tops read against dark sides and the tiers of a spruce keep their shape.
        if (foliage && in.qd.z > 1.5) {
            let cold = smoothstep(0.2, 0.8, clip_tint(world_block(in).xz, in.rel.xz, 2u, u32(round(log2(in.qd.z)))).a);
            // (near, where a voxel is many pixels wide, a frost that keeps the leaf texture; far, where it is a few pixels, the full white: the blend runs on the blocks a pixel spans)
            let px_blocks = max(length(dx), length(dy));
            let ramp = smoothstep(SNOW_PX_NEAR, SNOW_PX_FAR, px_blocks);
            let lum = dot(col.rgb, vec3<f32>(0.3, 0.59, 0.11));
            if (in.face == 1u) {
                let white = SNOW_COLOR * mix(0.8 + 0.5 * lum, 1.0, ramp);
                let cap = mix(SNOW_CAP_NEAR, SNOW_CAP, ramp) * cold * mix(SNOW_THIN_KEEP, 1.0, thin) * open_cov;
                col = vec4<f32>(mix(col.rgb, white, cap), col.a);
                snow_amt = cap;
                // (a thin white cap beside dark leaves is a dash that flips from frame to frame: it gives up part of its brightness)
                let bright = smoothstep(SNOW_BRIGHT0, SNOW_BRIGHT1, dot(col.rgb, vec3<f32>(0.3, 0.59, 0.11)));
                col = vec4<f32>(col.rgb * mix(1.0, SNOW_THIN_DIM, (1.0 - snow_thin(thick_quad)) * bright), col.a);
            } else {
                // a side: the real canopy's side is the leaf's dark green (the snow lies on the tops only; compared on the jungle / taiga cameras with the real chunks at the same
                // spot), so the side keeps its colour, a little lightened toward a snowy green, whatever the distance: the white tops then read against it as the tiers
                col = vec4<f32>(mix(col.rgb, col.rgb * SNOW_SIDE_KEEP + SNOW_SIDE_TINT, SNOW_SIDE_MIX * ramp * cold), col.a);
                // (the white the thin tops gave up: the sides carry it, so the region keeps its mean, the pixels no longer flip between a white dash and the dark green)
                let lent = min(thick * (1.0 - thin) / max(1.0 - thick, 0.25), SNOW_THIN_SIDE) * ramp * cold;
                col = vec4<f32>(mix(col.rgb, SNOW_COLOR * 0.9, lent), col.a);
            }
        }
    }
    var shade = array<f32, 6>(0.5, 1.0, 0.8, 0.8, 0.6, 0.6);
    // (vanilla's crossed squares take no directional shade)
    var lcol = lm_color(light);
    if (frame.ao.x > 0.5 && frame.misc.w < 0.5) {
        let sl = smooth_light_field(in);
        if (sl.z > 0.5) {
            lcol = lm_smooth(sl.xy);
        }
    }
    var rgb = col.rgb * lcol * select(mix(shade[in.face], 1.0, SNOW_LIFT * snow_amt), 1.0, is_card);
    var water = vec4<f32>(0.0);
    if (water_pass) {
        // the water pass: the exact renderer's colour formula (`parts/seam.wgsl`), so the two waters meet on the same numbers
        water = water_rgba(col, tint_rgb, shade[in.face], vec4<f32>(lm_color(light), 1.0), frame.misc.z);
        rgb = water.rgb;
    }
    if (frame.ao.x > 0.5 && frame.misc.w < 0.5) {
        rgb = rgb * ao_raw(in);
    }
    var a = col.a;
    if (frame.misc.w < 0.5) {
        if (leaf_hashed) {
            // (alpha-to-coverage: the coverage is the alpha; else the hashed test above was the cut)
            a = select(1.0, leaf_a, msaa);
        } else {
            if (a <= alpha_ref) {
                discard;
            }
            a = 1.0;
        }
    } else {
        a = water.a * water_k;
    }
    // (the terrain's fog function, every mode: `parts/lod_fog.wgsl`)
    let f = fog_keep(u32(frame.fog.x + 0.5), frame.fog.y, frame.fog.z, frame.fog.w, fog_dist(in.rel));
    // ATM-4: the biome atmosphere's haze before the game's own fog (the camera-relative position `in.rel` is the haze's ray)
    var hazed = rgb;
    if (frame.atm.haze.w > 0.0) {
        hazed = atmos_apply(frame.atm, in.rel, in.clip.xy, rgb);
    }
    // LOD-HAZE (not vanilla, `lod_haze`): a gentle aerial perspective from the real chunks' edge outward toward the fog colour (the fog_color lane already follows time of day,
    // weather and the biome atmosphere); `frame.ray0.w` = 0 leaves the colour untouched
    if (frame.ray0.w > 0.0 && (frame.fog.x == 1.0 || frame.fog.x == 4.0)) {
        hazed = mix(hazed, frame.fog_color.rgb, haze_amount(in));
    }
    return vec4<f32>(mix(frame.fog_color.rgb, hazed, f), a);
}
