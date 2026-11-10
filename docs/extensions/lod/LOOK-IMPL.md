# LOD look - implementation plan for LK-2..LK-8 (QUEUE `LOD-LOOK`, 2026-11-10)

Builder brief for the slices of `LOOK-PLAN.md` section 5 after LK-0 (debug views, `lod_debug_level`, `lod_look_shots.py`, baseline) and LK-1 (water), which
another agent builds. Vulkan only (GL draws no LOD). The user's decisions (LOOK-PLAN "User decisions") are binding: filtered real textures with the vanilla
look near the seam, stable dithered leaf holes that thin with distance, AO following Smooth Lighting, a 1-chunk dithered crossfade, plants balanced by
distance, the extras built and **on with LOD**, **no switches** for any of it. Follow-up (user): *"Voxy-style heavy GPU, DH-style seamless, full textures
nearby like Voxy, coloured noise texture far away like DH ... it's up to you to make it look and perform great."*

Read before starting a slice: this file's sections 1-2, then your slice. Code paths below are on main at `baef1907d`; LK-1 may move lines, not structure.
Rules: feature lane (own tests + `preland.py --quick --vm gcp`), screenshots and `gpu_gate.py` on the PC GPU in the background (bgproc, no focus), one
builder at a time on `lod.wgsl`.

## 0. What the research gave (ideas only; nothing copied)

- **Distant Horizons** (LGPL-3.0; its public API docs and changelogs only). Column data (vertical runs per column), flat per-block colours from the
  block texture, shaded at vertex generation with brightness / saturation multipliers. Since 3.2 real textures up to a configurable detail level
  (`maxTexturedLodDetailLevel`, ceiling raised 4 -> 8 in 3.3), flat colours beyond; 3.3 added mipmaps and TAA because textured far terrain was "grainy"
  and flickered. A **noise texture** on LODs: enabled, *steps* (noise cells per block), *intensity*, *dropoff* (blocks after which it fades out; 0 = never),
  documented as a 2x2-per-block noise. LODs **overlap** vanilla chunks by an "overdraw prevention" radius (a fraction of the vanilla distance) and since
  2.3 **vanilla chunks fade out** over the LODs drawn beneath (DH/vanilla fading). SSAO (samples, radius, strength, bias, min light, blur) as a screen pass.
  "Tint with avoided blocks": flowers / grass that are not drawn tint the block below.
- **Voxy** (MCRcortex; LICENSE: *All rights reserved. Do not redistribute*: public descriptions only, nobody reads its source). Five levels of 32^3
  voxel sections with mips (a representative block per 2x2x2), built as chunks are seen; GPU compute traversal of the hierarchy, hierarchical occlusion
  culling, multi-draw-indirect (a mesh-shader backend was added later); OpenGL 4.6. Real block textures on every face. Its issue tracker names the
  missing AO on LODs as the reason the transition shows.
- **Taken:** Voxy's textured near LOD and GPU-driven pipeline (we have it: L4, G1, G6); DH's textured-near / flat-far split, the per-block coloured noise
  far away (ours samples the tile's own colours: the noise has the block's palette), the overlap + vanilla fade-out at the seam, "plants tint the ground".
  Not taken: DH's SSAO (our AO is vanilla's corner rule in world space, LK-5), its column format, its brightness multipliers.

## 1. The look by distance (the core design)

`p` = pixels a block covers on screen (`1 / max(|d uvb/dx|, |d uvb/dy|)`, `uvb` in blocks), `S` = the tile's edge in texels (16 vanilla), `rate = S / p`
(texels per pixel). One rule set for every LOD level: the look depends on screen size, never on the level, so level borders do not change the look.

| tier | when | colour | cut-out (leaves) | extra |
|---|---|---|---|---|
| A vanilla | `rate <= 2` and `mipmap_levels` 0 | tile array level 0, **point** sampled (= the real chunks) | vanilla test `a > 0.1` + "behind-hole fill" (LK-3) | grass overlay, plant cards (LK-6), AO (LK-5) |
| B filtered | `rate > 2` (or mipmaps on) | `textureSampleGrad` trilinear, one level sharper (`BIAS` 0.5 on the gradients) | hashed alpha on coverage mips (LK-3) | plant cards fade out, cover tint fades in (LK-6) |
| C coloured noise | `p < 3` (block under 3 px), weight `smoothstep(3, 1.5, p)` | tile mean + world-anchored noise from the tile's own 4x4 mip | hashed alpha, more layers (canopy fill) | sky-visibility darkening (LK-8), aerial perspective (LK-8) |

Tier C is the DH idea with our twist: a block's noise value is a *random texel of the tile's 4 x 4 mip* (real colours of that block, not grey), cells grow
by powers of two so a cell never drops under ~2 px (no shimmer), two cell sizes cross-fade with a variance correction, and the amplitude falls with the
cell size (coarser mip). The hash is of world block coordinates: the same block has the same noise at every level and in every frame.

## 2. Shared formats (all slices use these; define once, extend in order)

**Quad v2** (`crates/mc-lod/src/mesh.rs` module doc + `pack_quad`): word 0 `x 0..5 | y 5..10 | z 10..15 | w-1 15..20 | h-1 20..25 | face 25..28 |
28 FLAG_WATER_TOP (LK-1) | 29 reserved for LK-1 | 30..31 leaf depth - 1 (LK-3)`. Face values 6 and 7 = plant cards (LK-6, L0 only). Word 1 `state 0..16 |
light 16..24 | 24..32 biome` until LK-4, then **0** (the tint comes from the clipmap; the byte stays reserved). Check LK-1's final layout first; if it took
bit 29-31, move leaf depth to word 1 bits 24-25 *after* LK-4 and keep it 0 until then.

**Section table entry v2** (`crates/render-vk/src/lod/cull.rs` `pack_entry`, `ENTRY_WORDS` 16; `lod_cull.wgsl` header comment): words 0..12 as now;
**13** side-data offset in words (`0xFFFF_FFFF` none, LK-5); **14** start of the plant cards inside the solid part, relative (LK-6; = solid count when
none); **15** skirt quad counts, 8 bits per side `-Z | +Z << 8 | -X << 16 | +X << 24` (LK-7; skirts are the last quads of the solid part). Solid part
layout: `[faces 0..5 (sorted, f1..f5 offsets)][cards][skirts -Z, +Z, -X, +X]`. `face_start(h, 6, count)` returns word 14, no longer `count`.

**Side data** (LK-5, extended by LK-6): one host-visible storage buffer (`HostBuffer`, `CpuToGpu`, sub-allocated with `terrain::alloc::RangeAlloc` like the
arenas, frees held back `FRAMES_IN_FLIGHT`), 64 MiB, per section: word 0 flags (bit 0 occupancy, bit 1 plant map), then occupancy 1229 words
(34^3 bits, index `(x+1) + 34*((z+1) + 34*(y+1))`, bit = `Class::Opaque`), then plant map 256 words (byte per column `x + 32 z`: bits 0..3 plant palette
index, 4..5 cover quartile, 6..7 spare). Occupancy only for levels 0..2 with solid quads; on overflow the section gets no side data (AO 1, no tint): never
a failure. The direct (CPU) path passes the offset in `Pc.info.z`.

**Bindings of `lod.wgsl`** (renumber freely, keep this list in the shader header): 0 Frame (dynamic UBO), 1 tiles, 2 faces, 3 tints (fixed kinds only
after LK-4), 4 `tile_tex: texture_2d_array<f32>` (LK-2, replaces the atlas), 5 sections, 6 `s_point` (nearest, REPEAT), 7 `s_tri` (linear/linear/linear,
REPEAT, anisotropy = the user's `anisotropic` when > 1: layers cannot bleed), 8 `tint_clip: texture_2d_array<f32>` (LK-4), 9 `side: array<u32>` (LK-5),
10 `cover: texture_2d<f32>` R8 (LK-7, shared with the terrain), 11 `fade_state: array<u32>` (LK-7, vertex stage).

**Frame lanes** (`Frame` in `lod.wgsl` = `uniform_bytes_ring` in `render-vk/src/lod/mod.rs`, test `the_uniform_block_has_the_size_the_shader_declares`):
add one `look: vec4<f32>` per slice that needs it (LK-2: x mipmap levels, y fancy graphics, z anisotropy, w time for animation-free noise = 0; LK-5:
`ao: vec4` x strength 0/1, y max AO level; LK-6: `plants: array<vec4<u32>, 4>` (16 palette entries), card range px; LK-7: fog curve `array<vec4<f32>, 8>`,
cover window, fade seconds, frame index, TAAU flag; LK-8: aerial / visibility constants). LK-7 removes the 8 KB bit mask from the uniform (cover becomes
a texture), so the block shrinks; keep `UNIFORM_STRIDE` a multiple of 256 and >= the size.

**CPU mirrors** (new `crates/render-vk/src/lod/look.rs`, pure functions, unit-tested; each shader constant also asserted by a test that greps `lod.wgsl`
for the `const` line): `tier_weights`, `lowbias32`, `hash_cell`, `noise_cell_scale`, `wyman_remap`, `leaf_layers`, `ao_corner`, `ao_face`, `band_weight`,
`ign`, `card_weight`, `plant_cover`, `aerial`, `sky_visibility`. Hash (public-domain "lowbias32"): `x ^= x>>16; x *= 0x7feb352d; x ^= x>>15; x *= 0x846ca68b;
x ^= x>>16`; `hash4(c, s) = lb(c.x ^ lb(c.y ^ lb(c.z ^ lb(s))))` (i32 bitcast to u32).

**Varyings added to `VsOut`** (LK-2/LK-5): `rel: vec3<f32>` (camera-relative position, `rel` in `place`), `lp: vec3<f32>` (section-local voxel units, `p`
before `* scale`), flat `side_off: u32`, flat `lvl_fade: u32` (level 0..4 | fade bits, LK-7). World block of a fragment (exact far from the origin):
`vec3<i32>(floor(rel + camf - n[face] * 0.5)) + cami` (the nudge puts a face on a block boundary into its owner).

**Format bumps.** LK-3 (leaf fill in mips), LK-5 (mip light), LK-6 (ground plant code) change mip content: bump the LOD format version LK-1 introduces
(client cache *and* server store `<world>/lod`, both caches). Encodings are chosen so old data reads as today: leaf fill `00` = full, ground code `00` =
no plants.

## 3. Slices

### LK-2 Textures: tile array, tiers A/B/C (M)

**Files.** `crates/client/src/lod_tables.rs` (`build`, `average`, new `tile_images`), `crates/client/src/atlas_mip.rs` (make `fill_transparent` and the
alpha-weighted box step `pub(crate)`; do *not* use its coverage-scaled alpha here), `crates/client/src/lod_draw.rs` (`tables`, animation in `tick`),
`crates/render-vk/src/lod/mod.rs` (`Tables`, `init`, `set_tables`, `bind_atlas` -> `set_tile_images` / `set_tile_layer`, `record`, `pipeline`), `lod.wgsl`
(`fs_main`), `crates/render-vk/src/lod/look.rs` (new), `crates/render-vk/tests/lod.rs` (`tables`, `atlas`).

**Data.** Layer edge `L = max sprite edge of the used tiles`, capped 64 (bigger sprites shrunk with the same filter); smaller sprites scaled up nearest
(point sampling stays exact). Levels `log2(L) + 1`. Per level, per texel: RGB = alpha-weighted box average of the four finer texels after
`fill_transparent` on level 0 (no dark fringes), A = **box average of binary coverage** (`a >= ALPHA_PASS_MIN` -> 1), so the mean alpha of any footprint is
its true coverage (LK-3's hashed test needs this; water keeps its real alpha ~0.7 because its texels are all partly transparent: for tiles with no
texel under 26 and some under 255 use the plain alpha average). Format `R8G8B8A8_UNORM` storing the game's gamma values (vanilla lights in gamma
space). Memory: ~350 tiles x 16^2 x 4 x 4/3 = 0.5 MB. Check `maxImageArrayLayers` (spec minimum 256): tiles beyond it fall back to edge 0 (mean colour).
Tile table v2: `[layer, edge (0 = mean only), mean RGBA8, flags]` (flags bit 0 cut-out, bit 1 animated; bits 8..31 reserved for LK-6). The mean is the
top level texel (read it with `textureLoad` instead; keep the word for the CPU path / tests). `LodTables` gains `images: Vec<Vec<Vec<u8>>>` (layer ->
level -> RGBA) and `animated: Vec<(u32 layer, usize sprite)>`.

**Animation.** In `LodDraw::tick`, for each `animated` entry whose sprite frame changed (`Sprite::frame_at` with the atlas' tick counter; the terrain's
animation code knows the counter), rebuild that layer's chain (16x16: microseconds) and `renderer.set_tile_layer(layer, levels)`; the renderer copies it in
`prepare` through its staging (no upload inside the rendering scope). Water, lava, fire, portal only; with `animated_textures` off nothing moves.

**Shader (fs_main, replaces the `textureLoad` + `mix`).**
```wgsl
let g = max(length(dx), length(dy));            // blocks per pixel (dx, dy taken first, uniform flow)
let S = f32(tile.y & 0xFFFFu);
let rate = g * S;
var uvw = in.uvb; if (in.face >= 2u) { uvw.y = -uvw.y; }
var col: vec4<f32>;
if (rate <= TIER_A_RATE && frame.look.x < 0.5) {
    col = textureSampleLevel(tile_tex, s_point, uvw, layer, 0.0);           // tier A: the real chunks' look
} else {
    col = textureSampleGrad(tile_tex, s_tri, uvw, layer, dx * BIAS, dy * BIAS); // tier B (BIAS 0.5; 1.0 when mipmaps are on, like the terrain)
}
let wc = 1.0 - smoothstep(NOISE_P1, NOISE_P0, 1.0 / g);                      // tier C weight: 0 at p >= 3, 1 at p <= 1.5 (P0 = 3, P1 = 1.5)
if (wc > 0.0 && S >= 4.0) {
    let top = f32(firstLeadingBit(u32(S)));
    let mean = textureSampleLevel(tile_tex, s_point, vec2(0.5), layer, top).rgb;
    let kf = max(log2(NOISE_CELL_PX * g), 0.0);                            // cells of 2^k blocks, at least ~2 px
    let k0 = floor(kf); let t = kf - k0;
    let d = (mix(noise_delta(blk, in.face, u32(k0), layer, S, mean), noise_delta(blk, in.face, u32(k0) + 1u, layer, S, mean), t))
            / sqrt(t * t + (1.0 - t) * (1.0 - t));                         // keeps the variance through the cross-fade
    col = vec4(mix(col.rgb, mean + NOISE_I * d, wc), col.a);
}
fn noise_delta(blk: vec3<i32>, face: u32, k: u32, layer: i32, S: f32, mean: vec3<f32>) -> vec3<f32> {
    let h = hash4(blk >> vec3<u32>(k), face | (k << 3u));
    let lv = min(u32(log2(S)) - 2u + k, u32(log2(S)));                     // 4x4 mip, coarser for bigger cells (the dropoff)
    let n = max(u32(S) >> lv, 1u);
    return textureLoad(tile_tex, vec2<u32>(h & (n - 1u), (h >> 8u) & (n - 1u)), layer, i32(lv)).rgb - mean;
}
```
Cut-outs until LK-3: tier A `a > misc.y`, else `a > 0.5`. Tint, shade, lightmap, fog unchanged after this. Start values: `TIER_A_RATE 2`, `BIAS 0.5`,
`NOISE_P0 3`, `NOISE_P1 1.5`, `NOISE_CELL_PX 2`, `NOISE_I 1.0`; LK-8 tunes them with the metrics.

**Tests.** `lod_tables`: coverage alpha of a half-hole tile is 0.5 at every level, colour of a two-colour tile with holes ignores the holes, water keeps
~0.7, upscaled 8 px sprite point-samples like the original, animated list holds water/lava. `look.rs`: tier weights at p = 1, 2, 3, 8; noise cell
`k` makes `p * 2^k >= 2`; variance correction gives std 1 at t = 0, 0.5, 1 (sampled). Headless `tests/lod.rs`: a stone field seen at 1 px/block is not flat
(8x8 luminance std > 0), at 16 px/block equals a point-sampled reference pixel for pixel; an animated layer changes the frame after `set_tile_layer`.
**Shots / GPU.** `lod_look_shots.py` all scenes, level sweep L0..L3: std ratio 0.8-1.25 in every band, pan shimmer <= truth, dE not worse than baseline.
`gpu_gate.py run --run base@OLD@lod=on,lod_ring=on,lod_ring_chunks=4 --run lk2@NEW@... --views 32 --proxy 4k` and 1080p: `#gp_lod` <= +0.15 ms proxy,
+0.02 ms RTX.

### LK-3 Foliage: hashed alpha, layering, fill (S-M)

**Files.** `mesh.rs` (`mesh_section`: leaf depth bits), `mip.rs` (`reduce_group`: fill code), `voxel.rs` (`ClassTable`: `leaves` flag next to `water`),
`crates/mc-core/src/lod_vox.rs` (`classify` sets it for `Material::Leaves`), `lod_tables.rs` (fast graphics: `build(.., fancy)` uses the opaque leaf
sprites and clears the cut-out flag, so LOD leaves are solid exactly when the real ones are), `render-vk/src/lod/mod.rs` (`pipeline`: alpha-to-coverage
when `samples > 1`, the terrain's F2 rule), `lod.wgsl`, `look.rs`.

**Mesher.** For a leaf face (owner is leaves, face visible), count leaf voxels from the owner inward (`-normal`), max 4, through the face neighbour section
if the run leaves this one; store `depth - 1` in bits 30-31. It joins the merge key (cell bits): canopies are fairly uniform, quad count must stay within
+10 % (test it on a forest section).
**Mip.** When the group's result is leaves: `fill = (sum over leaf children of child_fill) / 8`, `child_fill` = 1 at L0 (meta bits 2-3 there are vanilla
decay flags: ignore) else from its code; code `q = clamp(round((1 - fill) * 4), 0, 3)` with `fill >= 0.875 -> 0`; write `meta = (meta & 3) | q << 2`.
The "one leaf beats air" rule stays (shape), the fill thins it.

**Shader.** Effective layers: `n = min(1 + depth * 2^L * fill, 8)` (`fill` 1 at L0; a single leaf block gives 2 = front face + its back face seen through
the holes, as vanilla fancy draws all leaf faces). Then:
```wgsl
// tier A (vanilla): the texel test; a hole may show "the leaves behind" with the chance the deeper layers have
if (cut) {
  if (tierA) {
    if (col.a <= frame.misc.y) {
      let cov = textureSampleLevel(tile_tex, s_point, vec2(0.5), layer, top).a;   // the tile's coverage
      if (n <= 1.0 || u01(hash_cell(blk, face, texel0, 0u)) >= 1.0 - pow(1.0 - cov, n - 1.0)) { discard; }
      col = vec4(mean_rgb * BEHIND_SHADE, 1.0);                                       // BEHIND_SHADE 0.8
    }
  } else {
    let a = 1.0 - pow(1.0 - col.a, n);
    if (msaa) { out_alpha = a; }                                                      // A2C pipeline
    else if (a <= hashed_threshold(blk_n, face, texel_pos, lod)) { discard; }
  }
}
fn hashed_threshold(blk_n: i32, face: u32, tp: vec2<f32>, lod: f32) -> f32 {
  // tp: the texel position on the face, world anchored (block coord along the face axes * S + texel); lod = log2(rate * BIAS)
  let l0 = floor(max(lod, 0.0)); let t = max(lod, 0.0) - l0;
  let a = u01(hash4(vec3<i32>(vec2<i32>(floor(tp)) >> vec2<u32>(u32(l0)), blk_n), face | 0x100u));
  let b = u01(hash4(vec3<i32>(vec2<i32>(floor(tp)) >> vec2<u32>(u32(l0) + 1u), blk_n), face | 0x100u));
  let x = mix(a, b, t);
  let s = max(min(t, 1.0 - t), 1e-4);                                                 // Wyman & McGuire 2017: lerp of two uniforms -> uniform
  var r = (x - 0.5 * s) / (1.0 - s);
  if (x < s) { r = x * x / (2.0 * s * (1.0 - s)); } else if (x > 1.0 - s) { r = 1.0 - (1.0 - x) * (1.0 - x) / (2.0 * s * (1.0 - s)); }
  return clamp(r, 1e-6, 1.0);
}
```
`texel_pos` = `vec2(blk_u, blk_v) * S + fract(uvw) * S` along the face axes (`face_axes`), `blk_n` the plane coordinate. Holes are fixed to world texels
of the sampled level: they do not crawl when the camera moves, coverage equals the texture's, no sorting. Plant cards (LK-6) use the same path.
LOOK-PLAN's T2c (average including holes) is dropped: the holes are drawn, so the colour must be the leaves' own.

**Tests.** mip fill codes (8 leaves -> 0, 4 -> 2, 1 -> 3; L1 -> L2 average), decay bits at L0 ignored, depth bits on a 3-deep canopy, quad count delta;
`look.rs`: remapped threshold histogram uniform within 2 % at t = 0, 0.3, 0.5; `leaf_layers` values. Headless: a leaf wall at tiers A/B/C, fraction of
background pixels = `(1-a)^n` within 3 points; two frames with the camera moved half a pixel differ in < 5 % of the leaf pixels (stable holes).
**Shots / GPU.** jungle/forest and taiga scenes: sky-through-canopy within +-25 % of truth per band, pan shimmer <= truth; `#gp_lod` <= +0.1 ms proxy.

### LK-4 Biome tint clipmap (M)

**Files.** New `crates/client/src/lod_tint.rs` (CPU clipmap), `mesh.rs` (surface map out, see below), `lod_tables.rs` (`tinted` -> false for every
face: the biome leaves the merge key and the quad), `lod_render.rs` (`mesh_job` returns the surface; `LodTarget::upload` forwards it),
`lod_draw.rs` (owns `TintClip`, feeds real-chunk biomes, uploads dirty rows each tick), `biome_blend.rs` (`average`, reused), `render-vk/src/lod/mod.rs`
(`set_tint_rows(layer, x, y, w, h, rgba)`, window origins in the Frame), `lod.wgsl`.

**Surface map (mesher, CPU).** `SectionMesh.surface: Option<Box<Surface>>`, `Surface { top: [u8; 1024] (voxel y + 1 of the column's highest non-air,
non-plant voxel in this section, 0 = none), biome: [u8; 1024], plant: [u8; 1024] (LK-6) }`; only when the column's top is in this section (the up
neighbour has air at that column's bottom or is absent). The client keeps, per (level, section x, z), the surface of the highest section that has one.

**Clipmap.** 6 levels (texel = 1, 2, 4, 8, 16, 32 blocks; 256 x 256 texels each: windows 256 .. 8192 blocks) x 3 kinds (grass, foliage, water) =
18 layers of `RGBA8` 256 x 256 (4.7 MB), toroidal: column X at level k lives at texel `(X >> k) & 255`; origin per level `(cam >> k) - 128`, moved in steps
of 16 texels (re-fill the exposed strip only). Level 0 texel = vanilla's per-block colour: `biome_blend::average(radius, x, z, colour_of_biome)` with the
user's `biome_blend` (1 = vanilla 3 x 3) and `Colormaps::grass_color / foliage_color`, water `0xE0FFAE` in swamp else white (as `tint_color`). Source of
the biome per column, best first: the client world's chunk biome arrays (loaded real chunks: makes LOD L0 at the seam blend exactly like the real
chunks), the L0 surface maps, then the level-k surface maps. Level k > 0: 2 x 2 box of level k-1's colours where it has them, else the colours of
level-k biomes. Unknown columns: dilate from known neighbours (8 passes), else plains. Alpha of the grass layer = 255 until LK-8 writes sky visibility.
Rebuild on: window move, new surface maps (dirty texels), `biome_blend` change (`biome_blend::generation()`), colour maps change (resource reload).
Work on the `lod-tables` style worker thread; uploads go through `in_stream` like `set_cover`.

**Shader.** For tint kinds grass / foliage / water (fixed spruce / birch keep the `tints` table):
```wgsl
let X = vec2<i32>(floor(in.rel.xz + frame.camf.xz)) + frame.cami.xz;          // world column (exact)
var k = level_of_fragment;                                                    // the quad's level
loop { if (k >= 5u || all(abs((X >> vec2(k)) - (frame.clip_org[k] + vec2(128))) < vec2(120))) { break; } k += 1u; }
let layer = i32(k * 3u + kind - 1u);
var c: vec3<f32>;
if (k == 0u) { c = textureLoad(tint_clip, (X & vec2(255)), layer, 0).rgb; }   // per block, like vanilla
else {
  let pk = (in.rel.xz + frame.camf.xz + vec2<f32>(frame.cami.xz - (frame.clip_org[k] << vec2(k)))) / f32(1u << k);  // small numbers
  c = textureSampleLevel(tint_clip, s_tri, (pk + vec2(f32(frame.clip_org[k].x & 255), f32(frame.clip_org[k].y & 255))) / 256.0, layer, 0.0).rgb;
}
```
(`s_tri` REPEAT gives the toroidal wrap; the bilinear blend across texels is the far-away biome blend.)

**Tests.** `lod_tint`: on a plains / swamp edge the level 0 colour equals `GrassBlock`'s 3 x 3 average (compute it through the same function the block
renderer uses) for every column; radius follows `biome_blend`; a shifted window keeps the texels it kept; a level 1 texel = mean of its four level 0
texels. `mesh`: surface map of a stepped section; the quad count of a two-biome grass section drops versus `main`. Headless: a section across a biome edge
shows no step at a level border (L0 next to L1 at the same column colour within 2/255).
**Shots / GPU.** swamp border, forest, ocean + beach: tint dE per band <= 1.5 x floor, visible quad count (`LodStats`) down; `#gp_lod` <= +0.05 ms.

### LK-5 AO from occupancy, light of the surface's air (M)

**Files.** `mesh.rs` (`occupancy`), `lod_render.rs` (`mesh_job`), `render-vk/src/lod/mod.rs` (side-data buffer, `upload(.., side: &[u32])`, entry word 13),
`cull.rs` (`pack_entry`), `lod.wgsl`, `look.rs`, `mip.rs` (light rule), `lod_draw.rs` (AO option into the Frame).

**Occupancy.** 34^3 bits per section (levels 0..2 only, when it has solid quads): the section plus a 1-voxel apron from the six face neighbours
`mesh_job` already loads; **edge and corner apron voxels copy the nearest face-apron voxel** (no extra 20 section decodes; terrain is continuous, the
error is a faint AO change at a section's 12 edges - accept, the test below bounds it). Bit = `Class::Opaque` (leaves and glass do not occlude, as
`block_renderer::ao_light` uses `is_solid_block`).
**Rule** (vanilla's AO term only: `tesselate_with_ambient_occlusion` in `crates/client/src/block_renderer.rs` with `ao_light` 0.2 / 1.0): for each face
corner with sides `s1, s2` and diagonal `c` in the layer in front of the face, `k = s1 + s2 + (s1 && s2 ? 1 : c)`, corner AO `1 - 0.2 k` (centre in front is
air). Simplification against the port (deliberate, look-level): the "is the corner visible" test uses the front layer, not the layer beyond it.
Interpolate bilinearly over the voxel face; for coarse voxels (`S = 2^L` blocks) keep the vanilla gradient one block wide:
`u' = u < 0.5 ? min(u * S, 0.5) : 1 - min((1 - u) * S, 0.5)` (same for v). Strength: `frame.ao.x` = 0 with Smooth Lighting off, 1 with Minimum or
Maximum (check whether our `block_renderer` treats `ao` 1 and 2 differently for the AO term; mirror it if it does). AO multiplies the colour before the
lightmap like vanilla's vertex colour. Water and cards get none.
```wgsl
fn occ(base: u32, v: vec3<i32>) -> f32 { let i = u32((v.x + 1) + 34 * ((v.z + 1) + 34 * (v.y + 1))); return f32((side[base + 1u + (i >> 5u)] >> (i & 31u)) & 1u); }
// owner voxel: floor(lp) with the normal axis taken from round(lp[an]) - (positive ? 1 : 0); front = owner + n; eu, ev = unit steps along au, av
let su0 = occ(b, front - eu); let su1 = occ(b, front + eu); let sv0 = occ(b, front - ev); let sv1 = occ(b, front + ev);
let c00 = corner(su0, sv0, occ(b, front - eu - ev)); // ... c10, c01, c11
let ao = mix(mix(c00, c10, u2), mix(c01, c11, u2), v2);
rgb *= mix(1.0, ao, frame.ao.x);
```
**Mip light.** `reduce_group`: sky and block light = the **mean of the non-opaque children** (air, plants, water, leaves), rounded half up; max of all eight
only when every child is opaque (interior, unused). Keeps forest floors and overhang shadows dark at distance. Format bump.

**Tests.** `mesh`: occupancy bit for apron voxels from each neighbour; a flat plane across two sections has no AO difference along the seam;
`look.rs::ao_corner` = the four vanilla values 1.0/0.8/0.6/0.4 and equals a CPU run of the rule on a stair-step scene against
`block_renderer`'s AO for the same blocks (L0, within 0.01 at the face corners); mip light (canopy over ground keeps the shade). Headless: inner corner of
an L-shaped wall darkens to 0.4 x at the corner pixel, a coarse voxel's gradient is one block wide.
**Shots / GPU.** extreme hills, desert hills: SSIM up in 64-256 band, dE not worse; with Smooth Lighting off pictures equal LK-4's (exact);
`#gp_lod` <= +0.2 ms proxy, +0.025 ms RTX; side-data MB in `LodStats` (report it).

### LK-6 Grass sides, plant cards near, cover tint far (S-M)

**Files.** `lod_tables.rs` (overlay tiles, plant palette, `tint_kind` for side overlay), `mesh.rs` (cards, plant map), `mip.rs` (ground code),
`voxel.rs` (`ClassTable.ground` flag: grass 2, dirt 3, sand 12, mycelium 110, + backport ground blocks via `lod_vox::classify`), `render-vk/src/lod/mod.rs`
(card run, entry word 14, plant palette lanes), `lod_cull.wgsl` (`runs_of` / `face_start` with 7 runs, the card run only when the section's nearest distance
< card range), `lod.wgsl`, `look.rs`.

**Grass sides.** Tile flags word: bits 8..19 overlay layer (grass_side_overlay), 20..31 under layer (dirt). For a grass side face with `frame.look.y`
(fancy) set: the row of the fragment inside its voxel is `floor(fract(v_world / S_vox) * S_vox)` blocks from the voxel's bottom; the **top block row**
draws `grass_side` with `grass_side_overlay * grass tint` over it where the overlay's alpha passes (exactly `block_renderer` lines ~2109: base untinted,
overlay tinted); lower rows of a coarse voxel draw the dirt tile (a 4-block voxel side shows one fringe, like the hill). Fast graphics: no overlay, as
the real chunks.

**Cards (tier A/B, L0 only).** Mesher: each `Class::Plant` voxel whose block renders as crossed squares (render types 1 and 6: tall grass, ferns, flowers,
saplings, dead bush, mushrooms, reeds, crops as a cross) gives two quads, face 6 and 7, `w = h = 1`, state and the plant's own light. Vertex shader:
the two diagonals of vanilla's `drawCrossedSquares` (corners `0.5 +- 0.45` in x/z, height 0..1), facing chosen per vertex towards the camera (swap the
winding when the eye is on the back side; the solid pipeline culls back faces), uv 0..1 across, side sprite from `faces[state * 6 + 2]`, tint kind of
the plant (tall grass / fern: grass). Cut-out through LK-3's path with `n = 1`. Distance: `card_weight = smoothstep(CARD_P1, CARD_P0, p)` (0 under 3 px, 1 over 6 px) with `p` from the
fragment's distance (`focal_px / dist`, the Frame has the focal from the plan), `CARD_P0 = 6`, `CARD_P1 = 3` px per block: alpha `*= card_weight` before
the hashed test; the cull drops the card run beyond `CARD_P1`'s distance.
**Cover tint (all levels).** Plant map byte per column (L0: from the plant voxel above the ground, cover 3; L >= 1: from the ground voxel's meta code).
Ground meta code at L >= 1 (`reduce_group` when the result is a `ground` block): bits 0-1 cover quartile (`00` none, `01` <= 1/3, `10` <= 2/3, `11` more),
bits 2-3 kind (grass, fern, flower, dead bush) from the plants in the group or the layer just above it (read from the same or the upper child section in
`downsample`), at L >= 2 from the children's codes (mean cover, most frequent kind). The mesher masks these four meta bits out of the merge key for
`ground` states (the face table maps every grass meta to the same sprites). Shader on a `+Y` face of a ground block:
`cov = cover * plant_alpha * min(1, 1.27 * cos_t / max(sin_t, 1e-3))` (`sin_t = |view.y| / |view|`: vertical cards cover more of the ground at grazing
angles), colour `mix(ground, plant_mean * plant_tint, cov * (1 - card_weight))` - complementary to the cards, so the near band has cards and no tint, the
far band tint and no cards. Plant palette (16 entries `layer | tint kind << 16 | mean alpha << 24` in the Frame) from `lod_tables`.

**Tests.** mesh: two cards per tall grass at L0, none at L1; plant map bytes; ground code at L1/L2 (4 plants over 4 grass -> `11`); meta masked from the
merge key (quad count of a plains section equal with and without plants). `look.rs`: card and tint weights sum to 1 at every `p`; plant cover limits.
Headless: a card faces the camera from both sides; a grass hill side shows one fringe per voxel at L2.
**Shots / GPU.** plains, extreme hills sides: hillside and plains dE <= 1.5 x floor (the brown hills of D4 gone), std ratio in the 64-128 band;
`#gp_lod` <= +0.15 ms proxy (cards are the cost: if over, lower `CARD_P1` to 4).

### LK-7 Seams: dithered crossfade, refine fade, skirts, fog include (M)

**(a) Real <-> LOD crossfade (DH's overlap + vanilla fade, complementary dither).** CPU (`lod_ring.rs` new `cover_fade`, called from `LodDraw::cover`):
per chunk column of the 256 x 256 window a byte: 0 if the real renderer does not draw it; else `min(d, 2) * 127` where `d` = Chebyshev distance in
columns to the nearest column the real renderer does not draw **and the LOD is ready for** (`LodView::column_ready`; a real column next to unready LOD
gets 254 = no fade, never a hole). Upload as an `R8_UNORM` 256 x 256 texture (owned by `LodRenderer`, staging in `prepare`, replacing the uniform bit
mask), sampled LINEAR at `uv = (world_xz / 16 - window) / 256` (texel centres = chunk centres). `w_real = clamp((v - 0.25) / 0.5, 0, 1)`: 0 on the outer
edge of the last real row, 1 one chunk inside: a 16-block band. Threshold `t = ign(pixel)` (interleaved gradient noise, Jimenez 2014:
`fract(52.9829189 * fract(0.06711056 x + 0.00583715 y))`, + `frame_index * 0.618` when TAAU is on). **LOD** keeps a fragment iff `t >= w_real` (keeps the
`cpos` nudge for faces on chunk borders). **Real terrain** (`terrain.wgsl`, `crates/render-vk/src/terrain/renderer.rs` `pipeline`) keeps iff `t < w_real`:
the same function in a `band_cut` next to `fade_cut`, used by `fs_solid_fade` (selected when the LOD band is active, like `fade_seconds > 0`), `fs_main`,
the MSAA path (`fs_ms`: per-sample like the fade) and the translucent pass (discard, not alpha). The terrain needs the camera-relative world position
as a varying (add it if absent) and the cover texture + window in its pass uniform (`DrawParams` from `lod_draw::pass_hook`). LOD nodes: shrink the
"wholly under real chunks" tests by one chunk on each side (`lod_cull.wgsl` `exempt` with `u.cover`, `lod_render` removal of covered sections) so the
band's LOD exists. With the LOD off nothing changes (lane 0 = old path, byte-identical terrain).

**(b) Refine fade-in (`lod_fade`, 0.5 s).** New per-slot `fade_state: array<u32>` (`MAX_SECTIONS`, device-local, zeroed on upload of a slot): bit 31
shown, bits 0..30 the frame clock in 1/64 s when it changed. In `cs_cull`, only in the frame's first cull run (phase 0 or 1): `kept = keeps_node(...)`;
`kept && !shown -> shown@now`; `!kept && shown -> hidden@now`. A slot is binned if `kept` or (`!shown` and `now - t < T`). The vertex shader passes
`f = clamp((now - t) / T)` and the bit; the fragment keeps iff `t_px < f` (shown) or `t_px >= f` (hidden). A refine makes the parent hidden and its four
children shown **in the same frame** (`keeps_node` flips them together), so the two dithers are exact complements: no hole, no double. Phase 2 reads the
state. `T = 0` when `lod_fade` is off, on a camera cut (`HIZ_CUT_BLOCKS`), and for the CPU path. `LodRenderer::remove` holds a slot `T` before freeing it
so a fading-out node is not cut short.

**(c) Level-border skirts.** Mesher: per horizontal side, the faces it hid against the same-level neighbour where the owner is opaque and is one of the
**top two voxels** of its column on that boundary (the voxel above it, or the one above that, is not opaque): the height error of a one-level step is at
most one coarse voxel = two fine ones. Light = the voxel above's. Greedy-merged, appended after the cards, counts in word 15 (cap 255 per side; overflow
drops the rest). `cs_cull`: skirt side `s` is drawn when the same-level neighbour node is not drawn at this level, cheaply:
`!node_has(L, nbr) || accepted(L + 1, node_dist(L + 1, parent(nbr)))` (neighbour not ready, or its parent does not split); an extra run in `runs_of`.
Wrong guesses cost hidden overdraw or a slit (as today), never a crash.

**(d) Fog include.** `build.rs`: a line `//#include "parts/NAME.wgsl"` is replaced by the file (one level, `rerun-if-changed` covers `shaders/`). New
`parts/lod_fog.wgsl` with `fn fog_amount(mode, start, end, density, d) -> f32` including curve mode 4 (needs the host's `fn fog_curve_pt(i: u32) -> vec2<f32>`;
the LOD Frame gets the 16 points). The terrain keeps its own copy (parity-proof); a test asserts the curve function text of both files is the same.

**Tests.** `lod_ring::cover_fade` (values at the edge, next to unready LOD, holes); `look.rs::band_weight` (0 at the edge, 1 a chunk in, LOD + real keep
sets disjoint and covering for 10k random pixels); `cull.rs` reference of the fade states (`reference_slot` gains it) and skirt flags; mesher skirt
counts on a terraced section. Headless: two sections L0 / L1 side by side with a height step, camera on the border: zero sky pixels on the border with
skirts, some without; a refine mid-fade (test hook like `MC_GFX_CHUNK_FADE_HOLD`) shows parent + children with no sky pixel; fog mode 4 matches
`fog_curve::Curve::amount`.
**Shots / GPU.** all scenes with `lod_ring` N = 4 and 8 and the pans: seam step <= floor, pans show no pop (temporal metric), mid-fade shots for the user;
`#gp_lod` <= +0.1 ms, `#gp_terrain` <= +0.05 ms RTX with the band (the dithered solid pass loses early-Z only while the LOD is on, as FADE-IN does).

### LK-8 Extras on with LOD, tuning, user build (S-M)

**Aerial perspective** (`parts/lod_fog.wgsl`, LOD only): from the LOD start distance `d0` (ring N * 16, or the render distance) to the fog start `d1`:
`a = A_MAX * smoothstep(d0, d1, d)`, `rgb = mix(mix(rgb, vec3(luma(rgb)), DESAT * a / A_MAX), fog_color, a)`, `A_MAX 0.25`, `DESAT 0.3`. It is 0 at the
real chunks' edge (continuous across the seam) and follows the fog colour (time, weather, biome) like the fog it leads into.
**Sky-visibility darkening** (`lod_tint.rs`, alpha of the grass layers): column heights from the surface maps; per texel of level k, 8 directions x 4
steps at `2^k * {1, 2, 4, 8}` blocks (at least out to 32 blocks): `vis = 1 - mean(sin(max(horizon, 0)))`; shader `rgb *= mix(1, 1 - V_STRENGTH * (1 -
vis) * sky / 15, w_level)`, `V_STRENGTH 0.35`, `w_level = smoothstep(0.5, 2, L)` (AO covers L0/L1). Recomputed with the tint rows (cheap: 256^2 x 32 reads).
**Tuning.** With LK-0's metrics on all scenes and the level sweep, tune `TIER_A_RATE`, `BIAS`, `NOISE_*`, `BEHIND_SHADE`, `CARD_P*`, `A_MAX`,
`V_STRENGTH` to: std ratio 0.8-1.25, dE <= 1.5 x floor, shimmer <= truth, seam step <= floor. Record the final values and the numbers in
`docs/decisions/pending/lod-look.md`. **Build:** contact sheets (baseline vs final) to the user; `land.py --full` before the build.
**Tests.** `look.rs`: aerial is 0 at `d0`, monotonic, `A_MAX` at `d1`; visibility of a flat plane is 1, of a 1-wide 8-deep trench < 0.5. GPU
`#gp_lod` <= +0.05 ms.

## 4. Order, dependencies, budget

`LK-2 -> LK-3 -> LK-4 -> LK-5 -> LK-6 -> LK-7 -> LK-8`, strictly (each edits `lod.wgsl`; LK-3 needs LK-2's coverage alpha, LK-6 needs LK-3's hashed path,
LK-4's clipmap and LK-5's side data; LK-7's entry word 15 follows LK-6's word 14; LK-8 uses LK-4's clipmap and LK-7's fog include). LK-7 (a) and (d)
do not depend on LK-2..LK-6 and may go first if the seam is the user's priority. Budget for the whole look work (LOOK-PLAN 3): `#gp_lod` +0.8 ms on the
4K proxy, +0.1 ms on the RTX 4060 Ti at 1080p, split 0.15 / 0.1 / 0.05 / 0.2 / 0.15 / 0.1 / 0.05 by slice in order. Over budget: first narrow the
piece by distance (AO to L0-L1, cards to `CARD_P1 = 4`), then by `lod_quality` (Fast drops cards and AO beyond L0; Fine may spend 2x), never a new switch.

## 5. Points for the user (defaults chosen; say if you want otherwise)

1. "Heavy GPU" read as: Balanced keeps the plan's budget (+0.8 ms weak-GPU proxy), **Fine may use up to twice** (more card range, AO to L2, sharper
   tier B); Fast trims. Default as written.
2. Cards (real plant shapes) reach to ~6 px per block (about 150-200 blocks at 1080p), tint beyond. Default as written.

## 6. Sources (read 2026-11-10)

- DH graphics API: https://minecraft-lod-mod-8acf2e.gitlab.io/com/seibel/distanthorizons/api/interfaces/config/client/IDhApiGraphicsConfig.html ,
  noise: `.../IDhApiNoiseTextureConfig.html`, AO: `.../IDhApiAmbientOcclusionConfig.html`
- DH 3.3.0 changelog (mipmaps, TAA, `maxTexturedLodDetailLevel`): https://modrinth.com/mod/distanthorizons/version/3.3.0-1.21.1 ; DH/vanilla fading 2.3.0:
  https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1 ; noise / overdraw community answers: https://www.answeroverflow.com/m/1292279190866886718
- Voxy: https://github.com/MCRcortex/voxy (LICENSE.md: all rights reserved), https://modrinth.com/mod/voxy , https://deepwiki.com/MCRcortex/voxy (summary
  seen via search: compute traversal, occlusion, MDI, 5 levels)
- Wyman & McGuire, "Hashed Alpha Testing" (2017); Jimenez, "Next Generation Post Processing in Call of Duty: Advanced Warfare" (2014, IGN); Lysenko (0fps)
  AO for Minecraft-like worlds (2013); Losasso & Hoppe, "Geometry Clipmaps" (2004).

## User note (2026-11-10)

The user left the techniques to us ("it's up to you to make it look and perform great"), so the two defaults above stand: Balanced keeps the planned budget, Fine up to twice it, Fast trims; plant cards out to about 6 px per block, ground tint beyond.
