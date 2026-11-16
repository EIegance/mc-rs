# LOD tech T1-T7, hardened against the real code (2026-11-15, read-only, ~30 min)

Read: `best-lod-tech.md`, `lod-tech-2.md`, the three answer rounds of `lod-v2-plan:V2-PLAN.md`, and in main: `render-vk/shaders/lod.wgsl` (whole),
`mc-lod/src/{mesh,mip,voxel,select,codec}.rs` (the rules), `lod_cull.wgsl` + `lod/cull.rs` + `lod/mod.rs` (bindings, constants), `client/lod_render.rs`
(budgets), `lod_tables.rs`, `mc-core/lod_seed.rs` (`heights`).
**Nothing was compiled or run. Every ms / MB / % is an estimate; every code block is an uncompiled sketch.** Not read (check before coding): table
words 4-7 and 14-15 in `cull.rs`, the world target's depth/stencil format, how the LOD pass' fog start/end are chosen, `lod_cull.wgsl:330-350` in full.

## 0. Facts from the code that the drafts got wrong or did not know

| # | Fact (where) | Hits |
|---|---|---|
| A | `frame.look.xyzw` are all in use (mips, noise strength, point-tier limit, gradient bias). Spare: `frame.ao.yzw` only (`lod.wgsl:38-41`) | T1 (`look.w` = sel, `look.z` = top), T4 (`look.x` = strength: it is `look.y`) |
| B | Word 1 bits 24..32 are really free: `lod_tables::tinted` returns false always; word 0 bit 29 reserved; bits 30..31 = leaf depth, 0 on non-leaf faces (`mesh.rs:8`) | T1 ok; bit 30 is usable as a second flag on surface faces |
| C | The mip is "opaque wins", light = **max** over the 8 children, plants become air from level 1 (`mip.rs:65-135`). No fill for opaque voxels exists; water / leaf fill live in the state's meta nibble | T1 / T3 / T5 need a new plane: one format bump (`codec::FORMAT` 3 -> 4) |
| D | `downsample_over` keeps a non-`Real` base voxel under absent children (`mip.rs:149`): a stored parent is not always the pure reduction of its children | T1 `pd` |
| E | Selection: `accepted(l, d) = 2^l <= sel.x * d` with the **Euclidean** nearest distance of the node (`lod_cull.wgsl:120`, `select.rs:51`), no hysteresis | T1 band maths holds; any other norm in the shader must be bounded against it |
| F | Skirts (LK-7) are not in main (no `skirt` in `mc-lod`, shaders, `render-vk/src/lod`) | T1 relies on them |
| G | AO side data: 34^3 **bits** in a 64 MiB host buffer, `AO_MAX_LEVEL = 2`, table word 13 (`SIDE_WORD`); `lod.wgsl` bindings 0..9 used, `lod_cull.wgsl` 0..9 used | T3 takes binding 10 (+11), T7 pack pass binding 10 |
| H | Arenas: `ARENA_QUADS = 1 << 20`, at most 16 arenas a layer, table entry 16 words, `FACE_WORD = 8` | T2 ring = whole arenas |
| I | Real chunks draw from an **atlas** (`terrain.wgsl`), the LOD from a tile array; real water is vertex-lit and can be sloped | T6 "one shader, depth-equal" cannot work as written |
| J | `Sampler::heights(level >= 2)` returns `Vec<(u16, u16)>` for a node's 32 x 32 columns, sampled at the column **middle** from level 3 (`lod_seed.rs:299`) | T7 `lo` is not conservative |
| K | Render-thread budget today: `MAX_UPLOADS = 6`, `MAX_UPLOAD_BYTES = 1 MiB` a frame (`lod_render.rs:28-30`) | T2 / V2-2 pacing |

## T1. Morphing columns

**Failure cases and fixes**
1. **T-junction cracks inside the band (the big one).** Greedy quads are up to 32 voxels long; `m = smoothstep(Euclid)` is evaluated only at quad
   corners, so a long edge and the short edges beside it disagree by up to ~0.03 voxel (band 231 voxels wide at 1080p / 70 deg): a pixel centre falls
   in the gap on a few % of those edges: sparkle on silhouettes. **Fix:** `m` = a *linear* ramp of the **Chebyshev** distance `max(|dx|, |dz|)`. All quad
   edges are axis-aligned, so `m` is exactly affine along every edge except where it crosses a diagonal or a band end (4 thin lines instead of the
   whole band). Because of fact E the ramp must be done by `d_split / sqrt(2)`: **band = Linf in [0.50, 0.70] * d_split**. Bands of neighbouring
   levels still never overlap (previous level ends at 0.35).
2. **Fins and inverted faces.** `pd` can reach -2 voxels (a 1-column spike in a 2 x 2 group): the flagged top voxel's side faces invert and the
   unflagged voxel under it sticks out. **Fix:** clamp at mesh time `pd >= -(1 - drop/16) + 1/16` (the top never leaves its own voxel) and in the
   shader `max(.., bottom)`. Residual: <= 1 child voxel = <= 1 px at the switch, only at spikes; skirts cover the border.
3. **`pd` needs the parent.** Meshing level L would wait for level L+1 (against V2-2 "leaves before ancestors"). **Fix:** 2 x 2 x 2 groups never cross a
   section, so compute the parent's fill and "parent top is open" from the child section + its up neighbour (`Neighbors`) with the same pure
   function the mip uses. Where the stored parent differs (fact D, or an edit not yet re-mipped) the error is one quantum and the skirt covers it.
4. **"Column top" is wrong under overhangs, in cave mouths, on floating islands, in the Deep.** **Fix:** make it a per-face rule: *an up face of an
   opaque voxel whose cell above is not opaque* (and the top edge of that voxel's side faces). Parent counterpart: the parent voxel above is not
   opaque. Ceilings (down faces) never move. Water: never flagged (`FLAG_WATER_TOP` already gives 62.89 at all levels); a land group whose parent is
   water gets `pd = 0`.
5. **Level-0 morph next to real chunks.** Level 0 morphs at 385-540 blocks; the real ring at RD 32 reaches 512: morphed LOD tops beside vanilla
   blocks = a step at the seam. **Fix:** `m *= smoothstep(32, 96, distance outside the cover window)` (from `frame.win`).
6. **FOV breathing.** `sel` per frame follows sprint / speed FOV changes: every band and the GPU walk shift while sprinting. **Fix:** `sel` =
   quality / focal of the *settings FOV x zoom target*, not the dynamic modifier; one value written to both `CullU.sel.x` and `frame.ao.y`
   (debug assert they are bit-equal in `cull.rs`).
7. **Skirts stay** (fact F: build them in the seam slice): parent drawn inside `d_split` while children load, T7's hidden land at level 3 beside level 0,
   clamped spikes, fact D. The draft's "no skirt needed" is true only for the steady state.
8. Not a problem (checked): picking / collision (LOD is outside the real ring, never collided); 512 height (y moves by 1/16 and 1/4: exact in f32);
   biome edges (tint is per column from the clipmap); AO (reads the owner voxel `qx`, not the moved position).

```rust
// mc-lod/src/mip.rs. Aux plane (FORMAT 4): one u8 a voxel at levels >= 1 = fill4 (low, height in 16ths - 1) | cover4 (high, T5).
pub fn fill16(child_h16: [u8; 4]) -> u8 { // heights of the 4 child columns inside the group, in 16ths of the PARENT voxel (0..=16)
    let s: u32 = child_h16.iter().map(|&h| h as u32).sum();
    ((s + 2) / 4).clamp(1, 16) as u8
}
/// (drop, pd): drop in 16ths of the child voxel; pd in quarter child voxels toward the parent top, clamped so the top stays in its voxel.
pub fn surface_bits(child_h16: u8, cy: u8, parent_h16: u8, parent_open_above: bool) -> (u8, i8) {
    debug_assert!((1..=16).contains(&child_h16) && cy < 2 && (1..=16).contains(&parent_h16));
    let drop = 16 - child_h16;
    if !parent_open_above { return (drop, 0); }
    let c_top = cy as i32 * 16 + child_h16 as i32;          // 16ths of a child voxel above the group's floor
    let p_top = parent_h16 as i32 * 2;                      // parent 16ths -> child 16ths
    let lo = -(child_h16 as i32 - 1);                       // never below 1/16 above the own voxel's floor
    let pd = ((p_top - c_top).clamp(lo, 28) as f32 / 4.0).round() as i32; // quarter voxels
    let pd = pd.clamp((lo as f32 / 4.0).ceil() as i32, 7);
    debug_assert!((-8..=7).contains(&pd));
    (drop, pd as i8)
}
// mesh.rs: FLAG_SURFACE = 1 << 29; word 1 bits 24..28 = drop, 28..32 = pd (signed). Both join the cell key (bits 38..46 of the u64 cell).
```
```wgsl
// lod.wgsl place(), after the water block. frame.ao: y = sel (quality / focal), z = 2^top_level, w = morph on (0 / 1).
if ((q.x & 0x20000000u) != 0u && (face == 1u || (face >= 2u && cv > 0.5))) {
    let drop = f32((q.y >> 24u) & 15u) / 16.0;
    let pd = f32(bitcast<i32>(q.y) >> 28u) * 0.25;                       // arithmetic shift
    let hr = abs(origin.xz + vec2<f32>(p[0], p[2]) * scale);              // camera-relative; exact enough: cam is floored + camf
    let ds = 2.0 * scale / frame.ao.y;
    var m = clamp((max(hr.x, hr.y) - 0.50 * ds) / (0.20 * ds), 0.0, 1.0) * frame.ao.w;
    if (scale >= frame.ao.z) { m = 0.0; }                                 // top level has no parent
    m = m * ring_guard(hr);                                               // 0 within 32 blocks of the cover window, 1 from 96
    p[1] = max(p[1] - drop + m * pd, y);                                  // y = the voxel's floor: never inverted
}
```
**Look.** Band [0.50, 0.70] Linf: a top moves <= 1 voxel (1.4-2 px) over >= 0.2 d_split of walking (154 blocks at level 0): ~0.01 px a block walked, below
any pop. Residual dither for unflagged quads: e in [1.0, 1.15], Bayer 8 x 8; birth fade 0.35 s. Compare: FS / DS level-colour view (debug 1) pans,
sky pixels inside the terrain silhouette with skirts **off** (must be 0 in the steady state), level-border step metric, a sprint pan (no breathing).
**Perf.** Vertex-only. The cost is quads: `drop | pd` in the key. Measure quads at levels 1-3 on FS / DS before and after; accept <= +50 %; if more,
quantize `pd` to half voxels at levels >= 2 (voxel <= 2 px there).

## T2. Same-frame GPU mesher

1. **The cursor leaks on failure.** `atomicAdd` then "fail" leaves the cursor advanced: every later section of the frame fails too. Fix: on overflow
   `atomicSub(&ctl[0], total)` and set the failed bit; the CPU retries next frame.
2. **"Ring" must be whole arenas** (fact H): draws are (base, count) inside one arena, no wrap. Use 2 solid + 1 water arena slots (24 MB) as bump
   arenas, swapped when compaction has emptied one. Assert `base + total <= ARENA_QUADS`.
3. **Two writers on the section table.** The CPU rewrites table entries (uploads, births); `cs_alloc` writes the same words. Fix: a GPU-owned bit in
   `mw`; the CPU never writes base / count / face words of a slot while it is set, and clears it only after compaction. Take the word indices from
   `cull.rs` constants (only `FACE_WORD = 8`, `SIDE_WORD = 13` are confirmed here), never literals.
4. **Absent neighbour != open air.** `mesh.rs:331`: water beside a missing section makes no wall, beside real air it does. The apron needs an
   "absent" marker (state 0xFFFF) or the GPU mesh draws sea walls at the edge of the known world.
5. **Leaf depth looks 4 voxels deep** (`LEAF_DEPTH_MAX`), the apron is 1: the GPU cannot reproduce it at section borders. Fix: the decode worker
   writes it; upload = the u32 voxel with the unused biome byte replaced by `drop | pd` (or the water-top bit), plus a 16-bit leaf plane (6 x 2 bits)
   only for sections that hold leaves. One source of truth for T1's bits (the `mip.rs` function), a trivial GPU kernel, and the equality test stays exact.
6. **Bricks cannot be written by the compute pass**: RGBA4 is not a storage-image format. Fix: `cs_mesh` writes brick texels into a buffer, then one
   `vkCmdCopyBufferToImage` in the same frame (or the brick is built on the decode worker: it is 39 k cells of simple work).
7. **Sync.** Barriers: compute write -> (compute read for `cs_cull`) -> vertex-input + indirect read, all in the frame's command buffer, mesher before
   cull. Staging memcpy (157 KB a section) happens on the worker into a persistently mapped staging ring; the render thread only records copies.
8. **Spikes.** Budget by measured time, not by count: start N = 8 sections a frame, adapt with the pass' timestamp query to hold <= 0.7 ms GPU; skip
   sections that are all air or all opaque with opaque aprons before upload. `row` mask: `select(0xFFFFFFFFu, ((1u << w) - 1u) << a, w < 32)`.
9. **Edits / stale jobs.** A job carries (plan epoch, section stamp); `cs_alloc` cannot check it, so the CPU drops stale jobs before dispatch and a
   newer mesh simply replaces the slot. Pack swap: quads hold states, not tiles: nothing to redo.
Asserts: unit-face coverage set == `mc_lod::mesh` (incl. flags), no double cover, `sum(cnt) == table count`, face starts ascending.
**Perf (4060 Ti, estimates).** <= 0.7 ms a frame while filling, 0 when idle; upload <= 4 MB a frame. To measure: `ttd` cold 80 / 128 chunks, p99 frame
time during fill, sections / s.

## T3. Two-resolution shading bricks

1. **The pool arithmetic in the sketch is impossible** (2040^3). Two 3D textures, `R4G4B4A4_UNORM_PACK16` (sampled + linear is mandatory in Vulkan):
   full pool 1020 x 1020 x 34 = 900 bricks of 34^3 = 71 MB (binding 10); half pool 1008 x 1008 x 36 = 6272 bricks of 18^3 = 73 MB (binding 11).
   Slot -> origin with integer div / mod by 30 (full) or 56 (half). Tier "auto": 8 GB+ discrete = both pools; 4-6 GB = half pool only; the 64 MiB
   AO side buffer is freed when bricks are on (net +80 MB, not +144).
2. **Linear filtering reads light 0 from solid cells**: dark bleeding along every wall and step, mixed into what should be AO. Fix: at brick
   build, light of an opaque cell = mean of its open 6-neighbours (one dilation step); occlusion comes only from the R channel.
3. **AO calibration.** In the open layer in front of a face, the bilinear occupancy at a corner = (s1 + s2 + c) / 4, so `1 - 0.8 * r` is vanilla's
   `1 - 0.2 k` except when both sides are solid (k = 3 with c hidden): add that case to the CPU mirror's tolerance (<= 0.05), sample exactly at
   `vpos + 0.5 n` (no blend along the normal).
4. **Mip light is `max` today** (fact C): the exposed-mean rule changes stored mip light, so it belongs to FORMAT 4, with the fill plane.
5. **Memory pressure / T7.** No brick -> word 13 = `NO_SIDE` -> today's per-quad light. The energy test must include a brick / no-brick neighbour pair
   (mean luminance step <= 2 %), or the pool running full draws a patchwork.
6. Edits: a changed border voxel dirties the neighbour's apron: rebuild bricks with the same neighbour set the remesh already uses. Promote / demote
   full <-> half with hysteresis 4.5 / 3.5 px.
```wgsl
@group(0) @binding(10) var brick_full: texture_3d<f32>;   // 1020 x 1020 x 34
@group(0) @binding(11) var brick_half: texture_3d<f32>;   // 1008 x 1008 x 36
fn brick_shade(w: u32, vpos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {   // w = table word 13: slot | half << 31; vpos in section voxels
    let slot = w & 0x7FFFFFFFu;
    var t: vec4<f32>;
    if ((w >> 31u) == 0u) {
        let o = vec3<f32>(f32(slot % 30u), f32(slot / 30u), 0.0) * 34.0;
        let p = clamp(vpos + n * 0.5 + 1.0, vec3<f32>(0.5), vec3<f32>(33.5));
        t = textureSampleLevel(brick_full, s_tri, (o + p) / vec3<f32>(1020.0, 1020.0, 34.0), 0.0);
    } else {
        let o = vec3<f32>(f32(slot % 56u), f32((slot / 56u) % 56u), f32(slot / 3136u)) * 18.0;
        let p = clamp((vpos + n * 0.5) * 0.5 + 1.0, vec3<f32>(0.5), vec3<f32>(17.5));
        t = textureSampleLevel(brick_half, s_tri, (o + p) / vec3<f32>(1008.0, 1008.0, 36.0), 0.0);
    }
    return (1.0 - 0.8 * t.r * frame.ao.x) * lm_bilinear(t.g * 15.0, t.b * 15.0);   // 4 lightmap reads; s_tri must clamp, no mips
}
```
**Look.** AO 0.8 (vanilla) at level 0; half bricks give a 2-voxel gradient: fine at <= 4 px. Compare DS sand terraces and FS at level sweep 1/2/3
(mean luminance of a 64 x 64 block patch within 2 % across levels), a cave mouth (no black halo: fix 2), night with torches.
**Perf.** One 3D fetch + 4 lightmap reads replace up to 12 bit fetches of `ao_raw`: about neutral near, +0.03-0.08 ms far (estimate). Measure: LOD
solid pass ms with `MC_LOD_BRICKS` 0 / 1 at 1440p.

## T4. Histogram-true grain

1. **The amplitude term is a no-op**: `a = clamp(px * 2^lg, 0, 1)` is always 1 (a cell is >= 1 px by construction), so sub-pixel blocks keep full
   contrast and shimmer. Correct law: a pixel averages `1 / px^2` independent texels, so **`a = min(1, px)`** (px = pixels a block, shorter axis).
2. Fact A: strength is `frame.look.y`. Keep the existing two measures: `g_min` for the tier weight, `g` (long axis) for the cell size, and keep
   `NOISE_CELL_PX = 2` (a 1 px cell aliases without AA); keep the existing normalisation `/ sqrt(t^2 + (1 - t)^2)` of the two-cell blend, or the
   variance dips mid-blend.
3. Today's noise reads the tile's 4 x 4 mip (16 already-averaged colours: too little variance). T4 = the same code path with level 0 and
   `h % edge` on both axes, texel = `(h % edge) * (dims.x / edge)` for packs whose tiles are smaller than the array.
4. Cut-out tiles: retry once for alpha >= 0.5, else the mean; foliage coverage stays on the existing hashed path. Animated tiles: the array holds the
   current frame: nothing to do. Pack swap: nothing baked.
5. What it does **not** fix: a parent whose representative state differs from its children (grass / stone mixes) still changes colour at the
   switch. Measure it (level sweep dE at FS); if > 1, the mip needs a second-most-common state weight: not in this plan.
```wgsl
// replaces noise_delta's fetch; called with k and k + 1 as today
fn grain_texel(blk: vec3<i32>, face: u32, k: u32, layer: i32, edge: u32, step: u32) -> vec3<f32> {
    let h = hash4(blk >> vec3<u32>(k), face | (k << 3u));
    var c = vec2<u32>(h % edge, (h >> 12u) % edge);
    var t = textureLoad(tile_tex, vec2<i32>(c * step), layer, 0);
    if (t.a < 0.5) { c = vec2<u32>((h >> 6u) % edge, (h >> 20u) % edge); t = textureLoad(tile_tex, vec2<i32>(c * step), layer, 0); }
    return select(vec3<f32>(-1.0), t.rgb, t.a >= 0.5);        // -1: caller uses the mean
}
// col = mix(col, mean + look.y * min(1.0, 1.0 / g_min) * d, wc), and the px test first: fragments with wc == 1 skip textureSampleGrad.
```
**Look.** Strength 1.0 (the user's "histogram-true"); ramp filtered -> grain from 3.0 to 1.5 px as today, try 3.0 -> 2.2 on the sheets (a shorter
blend keeps real texture longer). Compare PL and S far bands: std ratio vs the truth shot = 1.0 +- 0.1, pan shimmer <= the filtered path.
**Perf (the biggest GPU win of the set).** Most LOD pixels are under 3 px a block; they drop the anisotropic grad sample for 2-3 loads:
-0.05..-0.15 ms at 1440p (estimate).

## T5. Plant / canopy cover law

1. Plants vanish in the mip (fact C): cover must be counted at level 0 before the reduce and carried as `cover4` in the aux plane (mean of the 4
   columns). Level 0 needs no storage (plant above = 15, else 0).
2. T1 owns word 1 bits 24..32 on surface tops: cover comes from a per-section 32 x 32 surface map (1 KB) in the side buffer. It needs a table
   word: check 14 / 15 in `cull.rs`; else put its offset in the side header.
3. No extra tint fetch: grass tops already read `clip_tint(kind 1)`: `plant_rgb = tallgrass_mean * that tint`. The tall-grass mean comes from
   `tiles[]`: one new uniform word (its tile index), rewritten on a pack swap.
4. Terrace risers: near, plants hide them; far, bare dirt sides show as stripes. Apply `0.5 * V` on side faces flagged `FLAG_SURFACE` of grass-kind voxels.
5. Snow biomes / snow layers: cover 0 where the top block is a snow layer; water columns 0. Light: plants are unshaded in vanilla: apply the light,
   not the AO, to the plant term. Statistical canopies (far forests) reuse the law but are a separate slice after V2-7.
**Look.** `k_top = 0.25`, `k_side = 0.5`, cot clamp 24 (c = 0.1 gives V = 0.71 at the horizon). Fit both k on the CPU reference integral in the
test, then PL across the hand-over ring: dE <= 1.5. **Perf.** < 0.02 ms (estimate).

## T6. Ring seam, water, localized AA

1. **Re-meshing edge chunks is a hitch source.** At RD 32 each chunk step re-meshes the old edge row: ~65 chunks x ~4 sections. And culling real
   faces against a **seed-built** LOD section that the server's world contradicts opens holes. **Fix (same picture, no re-mesh, no LOD query):** the
   dark line is the real water's side wall at the cut: collapse *fluid* side faces lying on the outer ring plane in `terrain.wgsl`'s vertex stage
   (ring rectangle in a uniform; an extension path, off with `lod` off). Solid edge faces stay: they are coplanar with LOD faces the cover mask
   already discards.
2. **Two water layers with depth-equal cannot work** (fact I: sloped real water, different texture source, vertex light). **Fix: cross-shade, not
   cross-draw.** Inside the 8-block band only the real water is drawn; its colour is `mix(real_shade, lod_shade, w)`, `lod_shade` = the LOD formula
   (tile mean x clip tint x lightmap of the cell above x `misc.z` alpha) written once in `shaders/parts/` and included by both. One layer: the
   draft's alpha-error formula disappears, and the equality test is "at w = 1 the real fragment == the LOD fragment for 1000 random inputs".
3. Localized AA needs a stencil bit: confirm the world depth format has one (not checked); otherwise mark pixels in a spare colour-attachment bit.
   Off whenever TAAU / SMAA / MSAA is on. With T1 the marked area is small (walls, trees, the seam band).
4. Cover-mask flips while chunks load pop a whole column: LK-7 (b) fade, shared Bayer index with the residual dither.
**Look.** Water band 8 blocks, smoothstep; opaque band 2 columns. Compare OS / DS: streak count 0, per-row luminance step across the ring <= noise
floor, and a fog check: the fog factor on both sides of the ring differs by <= 1/255 (if it fails, the fix is in the fog inputs, not the seam).
**Perf.** Seam: ~0. Localized AA 5 taps on 2-5 % of the screen: ~0.03 ms (estimate).

## T7. Horizon field

1. **`lo` from seed heights is not a minimum** (fact J: one mid-column sample a cell): a valley inside a cell is missed and land is wrongly hidden.
   Fix: seed cells use `lo = min(own, 8 neighbours) - 8`; exact min / max replace it as sections decode. Types: `heights` gives `u16`: convert with
   the world's -128 offset into the `i16` field; level 4 = one call per 512-block node (81 calls for 128 chunks).
2. **The `seen` flag is not "tested and visible".** It is also set to 1 on paths that are not a Hi-Z pass (`lod_cull.wgsl:333-348`, read it fully
   first): packing it promotes everything and T7 saves nothing. Pack a separate "passed the occlusion test this retest frame" bit.
3. **T7 breaks T1's steady-state invariant on purpose**: hidden land sits at level 3 inside finer rings, and when it turns `Near` its children
   appear already un-morphed. Needs skirts + the birth fade; say so in the tests (no-hole property with random hidden masks).
4. Underground: the eye lifted to the surface, and the mesh / seed workers cut to 1 while the eye is below its cell's `lo` (the user's answer).
5. Hysteresis 5 s, `PRE = 0.03`, erosion 2 cells, re-sweep at 8 blocks or |dy| > 2: as drafted. Replace the loose half-angle by the exact corner span.
Assert (property test, tolerance 0): no cell reached by a block-exact ray from the eye hull is `Hidden`. **Perf.** 0.3-0.8 ms a sweep on a worker
(estimate). Measure `ttd_view` on / off.

## Interactions: one format, shared buffers, frame order

- **One bump, FORMAT 4 / COMPAT:** aux plane `fill4 | cover4` at levels >= 1, exposed-mean mip light. Quad v2: word 0 bit 29, word 1 bits 24..32.
  Old caches rebuild once. T1, T3, T5 and T2's upload all read the same `mip.rs` functions.
- **Uniform:** `frame.ao.y` sel, `.z` 2^top, `.w` morph on; one new `vec4` (ring rectangle) + one word (tall-grass tile); `UNIFORM_SIZE` changes once.
- **Table word 13:** brick slot | half << 31 (bit data today). Surface map offset: a second word (to check).
- **Frame order:** plan result + T7 classes -> queues (CPU) -> staging copies -> `cs_mesh` count / `cs_alloc` / emit -> brick buffer-to-image copies
  -> `cs_cull` + Hi-Z + pack bits -> solid -> water -> localized AA -> readback copy. The same `sel` in cull and draw.

## Performance on an RTX 4060 Ti (targets to verify, 1440p, 128 chunks; all estimates)

| Pass | Target |
|---|---|
| cull + Hi-Z + pack | <= 0.10 ms |
| solid | <= 0.60 ms |
| water | <= 0.10 ms |
| localized AA | <= 0.03 ms |
| mesher, only while filling | <= 0.70 ms (adaptive) |
| render thread, LOD part | <= 0.5 ms a frame, p99 unchanged |

Biggest wins: (1) T4's early-out on far fragments; (2) T7 + T2: time until the visible land is final; (3) keeping T1's quad growth down (vertex
work is what scales with 128 chunks). Measure each slice with per-pass timestamp queries, quads drawn, `ttd` / `ttd_view`, p99 frame time during a fill.

## Build order (each slice: look metric / GPU ms / CPU ms)

| # | Slice | Accept |
|---|---|---|
| 1 | V2-0 rig + new metrics (silhouette sky pixels, per-pass ms, `ttd_view`) | metric selftests / baseline table / - |
| 2 | Seams: skirts + birth fade (LK-7), fluid-wall collapse, cross-shaded water band (T6) | OS / DS streaks 0, ring step <= noise / +<= 0.03 / no re-mesh on ring move |
| 3 | V2-2 fast refine + T7 (V2-2b) with fixes 1-2 | no coarser land at a crest reveal after idle / +<= 0.01 / `ttd` < 10 s, sweep <= 1 ms on a worker |
| 4 | FORMAT 4 + quad v2, CPU only (`mc-lod`): fill, cover, exposed-mean light, `surface_bits` | codec round trip, properties / - / quads <= +50 %, mesh ns <= +15 % |
| 5 | T1 shader morph + residual dither [1, 1.15] + localized AA | silhouette sky pixels 0 with skirts off, border step -70 % / solid pass <= +0.03 / - |
| 6 | T4 grain | far std ratio 1.0 +- 0.1, shimmer <= filtered / solid pass -0.05 or better / - |
| 7 | T3 bricks (two pools, dilation, auto tier) | luminance within 2 % across levels and brick / no-brick / +<= 0.08 / build <= 60 us a section |
| 8 | T2 GPU mesher | image == CPU mesh / <= 0.7 while filling / `ttd` cold 128 chunks, p99 unchanged |
| 9 | V2-3 zoom + LRU, V2-7 population, T5 cover law (+ canopies), tuning, `land.py --full` build | PL hand-over dE <= 1.5, 9-scene sheets / table at 32 / 80 / 128 / - |

Slices 2 and 3 run side by side (disjoint files); 4 beside 3; 6 beside 7 only if one of them leaves `lod.wgsl` alone (they do not: run in sequence).

## Questions for the user
None needed. Two mechanisms differ from the drafts but give the answer the user chose: the ring seam is cut in the shader instead of re-meshing
edge chunks, and the water band is one cross-shaded layer instead of two blended ones.
