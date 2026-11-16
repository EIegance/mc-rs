# Best-LOD technology for our game (2026-11-15, read-only study, ~25 min)

Read: `lod-v2-plan:docs/extensions/lod/V2-PLAN.md` (+ the 6 answers), playtest L1-L12, `mc-lod/src/{mesh,mip,voxel,select}.rs`,
`render-vk/shaders/{lod,lod_cull}.wgsl`. Nothing was built or run: **every cost below is an estimate, every code block is a design sketch that
has not been compiled**. No web lookups (time); CDLOD (Strugar 2010) and Voxy/DH are quoted from memory, ideas only.

Key fact that shapes everything: with the user's "2 px at the real FOV" rule, every level >= 1 is drawn with voxels of 1-2 px, and only level 0
ever shows voxels larger than 2 px (out to ~771 blocks at 1080p / 70 deg). So (a) level borders are 1-2 px events: they can be made *exactly*
continuous instead of hidden by dither; (b) per-voxel AO shape only matters inside level 0, beyond it only the *mean* brightness matters;
(c) at every level switch a block is <= 1 px, i.e. already in the grain tier (< 3 px): colour continuity there is a property of the grain rule.

## T1. Morphing columns (CDLOD for voxel tops) - replaces most of the dither crossfade (L6, L2 terraces)

**Problem.** V2-PLAN D3 moves the coarse top to the mean ground (fill plane) and hides the remaining switch with a Bayer crossfade in e in [1, 1.4]:
+15-25 % fragments, visible noise without AA (hence the user's localized-AA idea), and it does nothing for the slits at level borders (skirts do).

**Algorithm.** Each surface top (the topmost opaque voxel of a column, V2-4's rule) stores two numbers in the 8 free bits of quad word 1
(bits 24..32, biome = 0 since LK-4), flagged by word 0 bit 29 (`FLAG_SURFACE_TOP`, the reserved bit):
- `drop` (4 bits): top face at `y + 1 - drop/16` voxels (= the fill plane, quantized as the plan says; level 0: 0).
- `pd` (4 bits, signed, quarter voxels): where the *parent's* top for this column sits relative to this top, range [-2, +1.75] voxels (the exact
  possible range is (-2, 2): a parent voxel spans two child voxels).
The vertex stage moves the top (and the top edge of the side faces of the same voxel, exactly like `FLAG_WATER_TOP` does today) by
`m * pd/4` voxels, `m = smoothstep(0.7 * d_split, d_split, d_h)`, `d_h` = horizontal distance of the vertex, `d_split = 2 * scale / sel`
(`sel = quality / focal`, already `u.sel.x` / `PlanInfo`). Both are part of the merge key.

**Invariants (provable, CPU mirror).** (1) `keeps_node` accepts a parent only when its *nearest* point is >= d_split, so every point of a
level-L+1 node, and the whole shared edge to a split neighbour, has d_h >= d_split: there the level-L tops have m = 1 and sit on the parent
surface: the border is watertight for tops, no skirt needed. (2) The next band starts at 0.7 * 2 * d_split = 1.4 d_split > d_split: bands never
overlap, a vertex morphs toward one level only. (3) At the switch the geometry is identical, so the swap is invisible for tops; it follows the
real focal (zoom, FOV) for free because `sel` is per frame. Edge cases: parent column top is not a parent *top* (covered by another opaque
parent voxel, e.g. under a canopy or cliff): `pd = 0` and the residual dither handles it; children not ready (parent drawn inside d_split):
the neighbour's children are morphed by distance only, so a 1-frame mismatch is possible: keep LK-7's skirts for exactly that case and the
0.5 s birth fade. Water: `pd` for water tops is the difference of the two fill nibbles (normally 0: the sea is 62.89 at every level).
The dither crossfade stays, but only for quads without the flag (walls, canopies, builds) and with a narrower band [1, 1.15].

```rust
// mc-lod/src/mip.rs (V2-4 format bump): fill of a parent voxel and the morph delta of a child top. `fill` planes are u8 (255 = solid).
/// Fill of a parent = mean of its 8 children (level-0 children: 0 or 255 by `table.is_opaque`).
pub fn reduce_fill(child_fill: &[u8; 8]) -> u8 {
    ((child_fill.iter().map(|&f| f as u32).sum::<u32>() + 4) / 8) as u8
}
/// Top drop in 16ths of the voxel (0 = full voxel), never below 1/16 of height (the plan's `max(fill, 1/16)`).
pub fn top_drop(fill: u8) -> u8 {
    let h16 = ((fill as u32 * 16 + 127) / 255).clamp(1, 16); // height in 16ths
    (16 - h16) as u8
}
/// Signed quarter-voxel delta (child units) from the child's top to the parent's top over the same column.
/// `cy` = child's y inside the parent group (0 lower, 1 upper), `parent_is_top` = the parent voxel is its column's surface top.
pub fn morph_delta(child_fill: u8, cy: u8, parent_fill: u8, parent_is_top: bool) -> i8 {
    if !parent_is_top {
        return 0; // covered at the next level: the dither band owns this switch
    }
    let c_top = cy as f32 + 1.0 - top_drop(child_fill) as f32 / 16.0;          // child voxels above the parent's floor
    let p_top = 2.0 * (1.0 - top_drop(parent_fill) as f32 / 16.0);             // parent top, in child voxels
    ((p_top - c_top) * 4.0).round().clamp(-8.0, 7.0) as i8
}
/// Quad word 1 bits 24..32 for a surface top (mesh.rs, with `FLAG_SURFACE_TOP = 1 << 29` in word 0).
pub const fn surface_bits(drop: u8, pd: i8) -> u32 {
    ((drop as u32 & 15) | ((pd as u32 & 15) << 4)) << 24
}
```
```wgsl
// lod.wgsl place(): after the water block. frame.look.w = sel (quality / focal) of this frame, frame.look.z = top level (no parent above it).
if ((q.x & 0x20000000u) != 0u && (face == 1u || (face >= 2u && cv > 0.5))) {
    let drop = f32((q.y >> 24u) & 15u) / 16.0;
    let pd = f32((bitcast<i32>(q.y) >> 28u)) * 0.25;            // arithmetic shift: signed nibble
    let hrel = origin.xz + vec2<f32>(p[0], p[2]) * scale;        // camera-relative, horizontal
    let d_split = 2.0 * scale / frame.look.w;
    var m = smoothstep(0.7 * d_split, d_split, length(hrel));
    if (scale >= exp2(frame.look.z)) { m = 0.0; }
    p[1] = p[1] - drop + m * pd;
}
```
**Cost.** Vertex-only: ~0 ms on both GPUs. Quads at levels >= 1 +30-50 % (the plan's own number for the height in the merge key; `pd` adds
little since it correlates with `drop`). Saves most of the crossfade overdraw (plan: +0.05-0.1 ms on the 4060 Ti, roughly 3-5x that on an iGPU).
**Headless test.** CPU mirror of the vertex rule in `look.rs`: property test over random heightfields and cameras: for every vertex on an edge
shared by a level-L and a level-L+1 node, |y_L - y_L+1| <= 1/8 child voxel (the quantization); band non-overlap unit; lavapipe: debug view 1 at
FS, count background (sky) pixels inside the terrain silhouette = 0 with skirts disabled.

## T2. Same-frame GPU mesher: count -> GPU allocate + table write -> emit, drawn from a ring (L7, L5)

**Problem.** The plan's GPU mesher reads the quad count back a frame late, lets the CPU allocate and copies: 2-3 frames latency a section and
a CPU round trip in the hot path; it also demands the exact quad multiset of `mc_lod::mesh` (hard on a GPU, and not what matters).

**Algorithm.** One job = (section, face, slice): 192 jobs a section, a batch of up to N sections a frame. Input: the decoded section with a
1-voxel apron (34^3 u32, 157 KB raw; upload paced by bytes) + the class table. Three dispatches in one frame, *before* `cs_cull`:
1. `cs_mesh` mode 0 (count): per job a serial 32 x 32 greedy merge (keys computed on the fly, a 32-word `used` mask), writes `cnt[job]`.
2. `cs_alloc` (one invocation a section): prefix over its 192 counts (face-major, so the quads are sorted by face), `atomicAdd` on the ring
   cursor, writes `off[job]` and **the section's 16-word table entry itself** (solid_first, solid_count, f1..f5, arena = the ring's arena id).
   Ring full: count 0 and a `failed` bit; the CPU retries or meshes on a worker.
3. `cs_mesh` mode 1 (emit): the same loop writes the quads at `off[job]`.
The section is drawable in the frame it was dispatched. The CPU reads `(base, count)` back later only for bookkeeping, and a background
compaction (`vkCmdCopyBuffer` into the section's home arena, or the CPU greedy mesh when a worker is idle) frees the ring. **Invariant
(the test):** the set of (voxel, face, state, light, flags) unit faces covered equals `mc_lod::mesh`'s, and no unit face is covered twice; the
quad multiset need not match (GPU greedy = per-slice, same as the CPU's rule today, so it will usually match anyway). Water = the same shader
with `u.layer = 1` into the water arena. The same pass writes the shading brick (T3) from the same 34^3 input.

Priority (CPU, replaces "ancestors of the whole disc first"): `key = (in_frustum ? 0 : 1) << 31 | !pinned_base << 30 | quantized(1 / e)`,
`e = 2^level * focal / max(d, 1)` at the *target* (not eased) FOV; jobs carry the plan epoch and are dropped when stale.

```wgsl
// lod_mesh.wgsl (sketch). vox: batch of 34^3 aprons (u32 voxels, index (y*34+z)*34+x); cls: 2 bits a block id (0 air/plant, 1 translucent, 2 opaque).
struct MeshU { mode: u32, layer: u32, sections: u32, ring_cap: u32, slots: array<vec4<u32>, 64> }  // slots[i].x = table slot of batch section i
@group(0) @binding(0) var<storage, read> vox: array<u32>;
@group(0) @binding(1) var<storage, read> cls: array<u32>;
@group(0) @binding(2) var<storage, read_write> cnt: array<u32>;      // 192 a section
@group(0) @binding(3) var<storage, read_write> off: array<u32>;
@group(0) @binding(4) var<storage, read_write> ring: array<u32>;     // 2 words a quad
@group(0) @binding(5) var<storage, read_write> ctl: array<atomic<u32>>; // [0] ring cursor (quads)
@group(0) @binding(6) var<storage, read_write> table: array<u32>;
@group(0) @binding(7) var<uniform> u: MeshU;

fn class_of(v: u32) -> u32 { let id = (v & 0xFFFFu) >> 4u; return (cls[id >> 4u] >> ((id & 15u) * 2u)) & 3u; }
fn at(s: u32, p: vec3<i32>) -> u32 { let q = vec3<u32>(p + 1); return vox[s * 39304u + (q.y * 34u + q.z) * 34u + q.x]; }
// 0 = no face; else state | light of the open cell << 16, + 1 (mesh.rs face rule: solid vs not opaque; translucent vs not opaque and not itself)
fn key_at(s: u32, face: u32, sl: i32, a: i32, b: i32) -> u32 {
    var p: vec3<i32>; var n: vec3<i32>;
    let d = select(-1, 1, (face & 1u) == 1u);
    if (face < 2u) { p = vec3<i32>(a, sl, b); n = vec3<i32>(0, d, 0); }        // axes as mesh.rs face_axes: (x, z) / (x, y) / (z, y)
    else if (face < 4u) { p = vec3<i32>(a, b, sl); n = vec3<i32>(0, 0, d); }
    else { p = vec3<i32>(sl, b, a); n = vec3<i32>(d, 0, 0); }
    let v = at(s, p); let o = at(s, p + n);
    let cv = class_of(v); let co = class_of(o);
    let want = select(2u, 1u, u.layer == 1u);
    if (cv != want || co == 2u || (cv == 1u && (o & 0xFFFFu) == (v & 0xFFFFu))) { return 0u; }
    return ((v & 0xFFFFu) | ((o >> 24u) << 16u)) + 1u;
}
@compute @workgroup_size(64)
fn cs_mesh(@builtin(global_invocation_id) gid: vec3<u32>) {
    let job = gid.x; let s = job / 192u;
    if (s >= u.sections) { return; }
    let face = (job % 192u) / 32u; let sl = i32(job % 32u);
    var used: array<u32, 32>;
    var n = 0u; let base = off[job];
    for (var b = 0; b < 32; b++) { for (var a = 0; a < 32; a++) {
        if (((used[b] >> u32(a)) & 1u) != 0u) { continue; }
        let k = key_at(s, face, sl, a, b);
        if (k == 0u) { continue; }
        var w = 1;
        while (a + w < 32 && ((used[b] >> u32(a + w)) & 1u) == 0u && key_at(s, face, sl, a + w, b) == k) { w++; }
        let row = ((1u << u32(w)) - 1u) << u32(a);            // w = 32: wraps to 0 - 1 = all ones in WGSL u32 arithmetic only if written as select(); see note
        var h = 1; var grow = true;
        while (grow && b + h < 32) {
            if ((used[b + h] & row) != 0u) { break; }
            for (var i = 0; i < w; i++) { if (key_at(s, face, sl, a + i, b + h) != k) { grow = false; break; } }
            if (grow) { h++; }
        }
        for (var j = 0; j < h; j++) { used[b + j] |= row; }
        if (u.mode == 1u) {
            var x = u32(a); var y = u32(sl); var z = u32(b);
            if (face >= 2u && face < 4u) { y = u32(b); z = u32(sl); } else if (face >= 4u) { x = u32(sl); y = u32(b); z = u32(a); }
            ring[(base + n) * 2u] = x | (y << 5u) | (z << 10u) | (u32(w - 1) << 15u) | (u32(h - 1) << 20u) | (face << 25u);
            ring[(base + n) * 2u + 1u] = k - 1u;
        }
        n++;
    } }
    if (u.mode == 0u) { cnt[job] = n; }
}
@compute @workgroup_size(1)
fn cs_alloc(@builtin(global_invocation_id) gid: vec3<u32>) {
    let s = gid.x; var total = 0u;
    for (var j = 0u; j < 192u; j++) { total += cnt[s * 192u + j]; }
    var base = atomicAdd(&ctl[0], total);
    let h = u.slots[s].x * 16u;
    if (base + total > u.ring_cap) { table[h + 5u] = 0u; atomicOr(&ctl[1], 1u); return; }   // failed: the CPU path takes it
    table[h + 4u] = base; table[h + 5u] = total;
    var run = base;
    for (var j = 0u; j < 192u; j++) {
        if (j % 32u == 0u && j > 0u) { table[h + 7u + j / 32u] = run - base; }             // f1..f5 at words 8..12
        off[s * 192u + j] = run; run += cnt[s * 192u + j];
    }
}
```
Notes for the builder: the `row` mask needs `select(0xFFFFFFFFu, ((1u << w) - 1u) << a, w < 32)`; the flags (`FLAG_WATER_TOP`,
`FLAG_SURFACE_TOP` + T1 bits, leaf depth) come from a second per-voxel input word (the fill / aux plane) and join `k`; arena id for the ring goes
into `mw`. Light = the open cell's light as in `mesh.rs` (check `OPEN_LIGHT` for absent neighbours: the apron is filled with `OPEN_AIR`, water aprons with water).

**Cost (estimate).** 192 serial 1024-cell loops a section, ~2-4 k buffer reads each: 4060 Ti ~30-60 us a section for both modes, so 100
sections a frame ~4-6 ms GPU *only while filling* (budget it: N = 16-32 a frame = ~1 ms); iGPU 5-10x slower: N = 2-4 or the CPU path
(decided by a 1-section timing at startup). Memory: ring 32 MB + input staging 157 KB x N. Upload is the real limit: 157 KB a section,
8 MB/frame = 50 sections/frame = 3000/s vs 120/s today; a cold 80-chunk fill (~8 k sections) in seconds if decode keeps up.
**Headless test.** lavapipe: 200 fuzzed sections + the bench world's: unit-face coverage set == CPU mesher, no double cover, table
`f1..f5` sorted-by-face check; ring-full path falls back; then drawn image == CPU-mesh image (bit equal, same quads coverage).

## T3. Two-resolution shading bricks with *exposed-mean* mips (L11) - 512 MB -> ~120 MB

**Problem.** D4's 34^3 RGBA4 brick for every resident section costs 512 MB on Ultra and still steps if a coarse texel is the mean over *all*
cells (buried cells darken the surface; that was f8153b77c's failure mode).

**Algorithm.** Keep D4's field idea, change two things. (1) *Mip rule:* light of a coarse cell = mean over children that are **open and
exposed** (non-opaque with at least one opaque 6-neighbour, or open sky above the column); if none, mean over open children; occupancy R =
the fill plane (shared with T1). By construction the light a coarse face samples equals the area mean of what the finer faces sample, so the
mean luminance of a region is the same at every level (the invariant to test). (2) *Brick LOD:* a full 34^3 brick only where a voxel is
>= 4 px at the base FOV (level 0 within ~385 blocks, ~1.5 k bricks = 118 MB at RGBA4... trimmed to sections that have quads: ~600 = 47 MB);
everywhere else an 18^3 half brick (11.7 KB; ~6 k = 70 MB): there a voxel is 1-4 px and AO is a 2-voxel-wide gradient at most. Zoom promotes
half -> full with T2's pass (same input). Low tier: half bricks only (~32 MB), then the plan's baked per-quad mean.
```wgsl
// lod.wgsl: section table word 13 = brick slot | half << 31. Pool: texture_3d<f32> (RGBA4 unorm), linear sampler, 1-texel apron per brick.
@group(0) @binding(10) var brick_tex: texture_3d<f32>;
fn brick_shade(slot_word: u32, vpos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {   // vpos: position in section voxels (0..32)
    let slot = slot_word & 0x7FFFFFFFu;
    let half = (slot_word >> 31u) == 1u;
    let edge = select(34.0, 18.0, half);
    let per_row = select(60u, 113u, half);                                    // 2040 / 34, 2040 / 18 (rounded down)
    let org = vec3<f32>(f32(slot % per_row), f32((slot / per_row) % per_row), f32(slot / (per_row * per_row))) * edge;
    let p = (vpos + n * 0.5) * select(1.0, 0.5, half) + 1.0;                  // +1: the apron; open cell in front of the face
    let t = textureSampleLevel(brick_tex, s_tri, (org + clamp(p, vec3<f32>(0.5), vec3<f32>(edge - 0.5))) / vec3<f32>(2040.0, 2040.0, 2040.0), 0.0);
    let ao = 1.0 - 0.8 * t.r * frame.ao.x;                                    // remap constant fitted to vanilla's corner rule (LK-5 mirror)
    let lm = frame.lightmap[u32(t.g * 15.0 + 0.5) * 16u / 4u];                // sketch: the real lookup is lm_color(sky << 4 | block) done bilinearly
    return vec3<f32>(ao) * lm_bilinear(t.g * 15.0, t.b * 15.0);
}
```
```rust
// mc-lod: one coarse brick texel from 8 children (sky, block in 0..15; `open` / `exposed` from the class table and the 6-neighbourhood).
pub fn reduce_light(kids: &[(u8, u8, bool, bool); 8]) -> (u8, u8) {
    let pick = |f: &dyn Fn(&(u8, u8, bool, bool)) -> bool| {
        let (mut s, mut b, mut n) = (0u32, 0u32, 0u32);
        for k in kids.iter().filter(|k| f(k)) { s += k.0 as u32; b += k.1 as u32; n += 1; }
        (n > 0).then(|| (((s * 2 + n) / (2 * n)) as u8, ((b * 2 + n) / (2 * n)) as u8))
    };
    pick(&|k| k.2 && k.3).or_else(|| pick(&|k| k.2)).unwrap_or((15, 0))
}
```
The pool layout numbers and the lightmap lookup above are placeholders: the builder must fit them to `frame.lightmap` and the real pool size.
**Cost (estimate).** One trilinear 3D fetch replaces `ao_raw`'s bit fetches: 4060 Ti +0.03-0.08 ms, iGPU +0.2-0.4 ms (3D fetches are slow
there: Low tier = baked per-quad mean, no fetch). **Headless test.** CPU mirror: level-0 face vs vanilla corner AO/smooth light within 2 %;
*energy test*: mean shaded luminance of a 64 x 64 block patch at levels 0..4 within 2 % on sand terraces, forest, cave mouths (DS / FS).

## T4. Histogram-true grain without baking + continuous into the level switch (L10)

**Problem.** D6 bakes an 8 x 8 grain layer per tile and adds a pipeline; LK-2's tier C runs after the trilinear fetch (adds cost).

**Algorithm.** Below 3 px a block, a block's colour = **one real texel of its own tile, picked by a world-anchored hash**:
`textureLoad(tile_tex, hash(block, face) & 15, layer, 0)`. The far field then has exactly the tile's palette and variance (colour-matched by
construction, pack-agnostic, no bake, no new texture), costs one unfiltered load, and is stable under camera motion (anchored to the block).
Below 1 px a block the grain would alias: attenuate it toward the tile mean by `a = clamp(px, 0, 1)` (averaging 1/px^2 independent texels
shrinks the deviation by px) and anchor the hash to cells of `2^ceil(-log2 px)` blocks, crossfaded between the two nearest cell sizes
(the existing `NOISE_CELL_PX` scheme). At a level switch (block <= 1 px) the colour is the mean plus a small cell grain whose cell is larger
than a voxel of either level: parent and child give the same colour when their representative state is the same, which removes the colour pop
T1 cannot. Between 3 and 4.5 px blend from the filtered texture (existing `NOISE_P0/P1` ramp). Alpha-tested tiles (leaves): the hash picks
among texels with alpha >= 0.5 by retrying with `h >> 8` once, else the mean. Tint and T3 shading multiply afterwards, as today.
```wgsl
fn grain_color(blk: vec3<i32>, face: u32, layer: i32, mean: vec3<f32>, px: f32) -> vec3<f32> {   // px = screen pixels a block
    let lg = max(ceil(-log2(max(px, 1e-3))), 0.0);                 // cell = 2^lg blocks, so a cell is >= 1 px
    let f = clamp(lg + log2(max(px, 1e-3)), 0.0, 1.0);             // 1 at the cell's birth size (1 px), -> 0 toward 2 px... crossfade weight
    let c0 = blk >> vec3<u32>(u32(lg));
    let c1 = blk >> vec3<u32>(u32(lg) + 1u);
    let h0 = hash4(c0, face * 8u + u32(lg));
    let h1 = hash4(c1, face * 8u + u32(lg) + 1u);
    let t0 = textureLoad(tile_tex, vec2<i32>(i32(h0 & 15u), i32((h0 >> 4u) & 15u)), layer, 0).rgb;
    let t1 = textureLoad(tile_tex, vec2<i32>(i32(h1 & 15u), i32((h1 >> 4u) & 15u)), layer, 0).rgb;
    let a = clamp(px * exp2(lg), 0.0, 1.0);                        // a cell covers px * 2^lg pixels: 1..2 -> full amplitude
    return mean + (mix(t1, t0, f) - mean) * a * frame.look.x;      // look.x: grain strength (1 = histogram-true)
}
```
(`f` must be fitted so the two cell sizes swap with no visible beat: tune on the pan-shimmer metric; tiles larger than 16 px use `& (edge-1)`.)
Put the px test *first* in `frag` so far fragments skip `textureSampleGrad` entirely (a branch on a varying-derived value, derivatives taken
before it as today); a separate far pipeline (V2-9's cull class) is then an optimisation, not a need.
**Cost (estimate).** Far fragments: 2 loads instead of a trilinear grad sample + noise: 4060 Ti -0.05..-0.1 ms, iGPU -0.2..-0.5 ms at 1080p.
No memory. **Headless test.** CPU mirror: over 4096 hashed blocks the grain's per-channel mean and std equal the tile's within 3 %;
lavapipe pan sequence at PL / S: temporal std of far pixels <= the filtered path's; level sweep 1/2/3 dE at FS <= 1.

## T5. View-dependent plant cover and statistical canopy that integrate to the near look (L9, L3)

**Problem.** Cards stop (1.5 px), then the ground loses its plants: a brightness / hue line; a flat "cover tint" is wrong at grazing angles,
where real grass hides nearly all ground. Far forests need the same treatment for canopies over ground.

**Algorithm.** One quantity per grass voxel at every level: **plant cover** c in [0, 1] (share of its columns that carry a plant; the mip
keeps the mean: 2 bits in the grass voxel's meta as D6 says, or 4 bits in the aux plane of the V2-4 bump - recommended, one format bump).
Three representations, each *defined* as the integral of the previous one: (1) real-size cards while a plant >= 1.5 px (LK-6); (2) level-1
card clusters; (3) beyond, the top face colour is `mix(ground, plant_mean, V)` with the visibility of plants from the view direction:
`V = 1 - exp(-c * (k_top + k_side * cot(phi)))`, phi = elevation of the view ray above the ground plane (`cot = length(v.xz) / |v.y|`),
`k_top` = the cross card's footprint seen from above (~0.25 with alpha), `k_side` = its mean projected side area per block (two 1 x 0.8 quads
at 45 deg, texel coverage ~0.45: ~0.5). At the hand-over distance (1.5 px a plant) blend cards out with their own hashed alpha while V fades
in over the same range, so the mean colour is constant through it. Plant mean colour = the tall-grass tile's opaque-texel mean x biome grass tint
(clipmap), lit by T3. The same formula with `c` = canopy cover and `k` from tree height handles **statistical forests far** (D5): leaf-top
voxels at ground + height by the biome's decorator density, and the ground between them tinted by V (forest floors go dark-green at grazing
angles, as near). Snow biomes: plants get the snow tile mean on top by the biome flag. Water columns: c = 0 (lily pads ignored).
```wgsl
// lod.wgsl, top faces of grass-kind voxels beyond the card range. cover4: 4-bit plant cover of the voxel (aux plane -> quad word 1 bits 24..28 when
// FLAG_SURFACE_TOP is clear, or the surface map); plant_rgb: tall-grass mean * biome tint; fade: 0 where cards are still drawn, 1 beyond.
fn plant_cover(ground: vec3<f32>, plant_rgb: vec3<f32>, cover4: u32, rel: vec3<f32>, fade: f32) -> vec3<f32> {
    let c = f32(cover4) / 15.0;
    let v = normalize(rel);
    let cot = min(length(v.xz) / max(abs(v.y), 1e-3), 24.0);     // clamp: the horizon ring stays finite
    let vis = 1.0 - exp(-c * (0.25 + 0.5 * cot));
    // self-shadow of the tufts: vanilla draws plants unshaded at the cell's light, the ground under AO: keep the plant term un-AO'd
    return mix(ground, plant_rgb, vis * fade);
}
```
Bit conflict to resolve in V2-4: surface tops use word 1 bits 24..32 for T1; so cover comes from a per-section 32 x 32 *surface map* in the
`side` buffer (4 bits cover + 4 bits spare per column, 1 KB a section; `Surface` in `mesh.rs` already carries per-column data), fetched in the fragment.
**Cost (estimate).** A few ALU ops + one buffer fetch on grass tops: < 0.02 ms 4060 Ti, < 0.1 ms iGPU; cards as the plan (+0.1-0.3 ms).
**Headless test.** Reference integral on the CPU: render (software, in the test) a 64 x 64 field of real cards at cover c from elevation phi,
measure the plant pixel share, compare with V within 0.05 for c in {0.1, 0.3, 0.6}, phi in {5, 15, 45, 80} deg (this also fits k_top / k_side);
PL scene dE across the hand-over ring <= 1.5.

## T6. Seam stitch against real chunks, incl. water (L2)

**Problem.** Dark line across water, blue outline at shallow water, terrace gaps at the ring. At the ring the LOD is level 0 (ring << 771
blocks), so this is not a coarse-level problem: it is two renderers disagreeing on the same blocks, plus missing geometry at the cut.

**Algorithm.** (1) *One authority per column, both sides told:* the cover mask (`frame.mask`) already discards LOD fragments under real
columns; add the mirror for the real side: real chunks in the outermost ring get a per-chunk "LOD neighbour" bit set (4 sides) and their mesher
treats that neighbour as **present** for face culling (water against water hidden, solid side faces culled as if the LOD's block were there:
we have the LOD section, so ask it: `Section::get`). This kills the fluid side wall (dark line) and the double side faces at terraces; it is an
extension path (vanilla meshing when `lod` is off). The chunk re-meshes when the ring moves (already happens when a neighbour loads).
(2) *Opaque band:* LK-7's dithered 2-column band, but the LOD side keeps drawing **under** the band's real columns only where the real
fragment is discarded (complementary threshold from the same Bayer index), so there is no double shading. (3) *Water band (blended, no
dither):* over the outer 8 blocks of the real ring, real water alpha *= (1 - w) and LOD water alpha *= w, w = smoothstep across the band, LOD
water drawn with depth-equal on the same plane (62.89, identical vertices at level 0) so the sum is one layer of water. Needs the LOD water
shader to be *the same function* as the real one (same tile + animation frame, biome water tint, light, fog): move it into a shared WGSL include
and test equality. (4) *Blue outline:* expected cause = the LOD draws a water top where the real side shows the sand under 1-block water
through translucent water with different light / no floor contribution (LOD floor under water is lit with the water voxel's attenuated light):
after (3) the colours are equal by test; if the outline remains, V2-0's views decide. Shoreline at levels >= 1: the plan's "half the top layer"
rule, plus T1's `drop` on the beach voxel.
```wgsl
// shared include (real terrain water + lod water): the band weight from the fragment's world column and the ring rectangle (blocks, x0 z0 x1 z1).
fn seam_w(world_xz: vec2<f32>, ring: vec4<f32>, band: f32) -> f32 {
    let d = min(min(world_xz.x - ring.x, ring.z - world_xz.x), min(world_xz.y - ring.y, ring.w - world_xz.y));   // > 0 inside the real ring
    return 1.0 - smoothstep(0.0, band, d);                        // 1 at the ring edge (LOD owns), 0 `band` blocks inside (real owns)
}
// real water fragment:  out.a = a * (1.0 - seam_w(wxz, frame.ring, 8.0));
// LOD water fragment (drawn over the band too: its cover-mask discard is skipped for water inside the band):
//                       out.a = a * seam_w(wxz, frame.ring, 8.0);   // outside the ring d < 0 -> w = 1
// opaque: real keeps the fragment when bayer8(px) >= seam_w * 64, the LOD keeps it when bayer8(px) < seam_w * 64 (same px, same index).
```
Exact two-layer blend error: result alpha = a(1-w) + a w - a^2 w(1-w) <= a - a^2/4: at a = 0.6 up to 9 % less opaque mid-band: correct with
`a' = 1 - sqrt(1 - a)`-style per-layer alpha if the shots show it. **User's localized AA:** write the band / crossfade pixels into one stencil
bit (the dithered quads set it), then a 5-tap edge-aware resolve pass with stencil test equal: cost proportional to band pixels (2-5 % of the
screen: < 0.05 ms 4060 Ti, ~0.2 ms iGPU). With T1 the bands are small, so this stays cheap.
**Headless test.** Mesh unit: a real chunk at the ring with LOD neighbour bits emits no fluid side face and no solid face toward a LOD
block that is opaque; shader equality: LOD water colour == real water colour for 1000 random (biome, light, fog, frame) inputs (CPU mirror or
lavapipe 1 x 1 renders); OS / DS: streak count 0, per-row luminance step across the ring <= noise floor; band complementarity property test.

## Not developed here (time): streaming / compression
One note only: T2 makes the *decoded section* the unit of work, so the cache that matters for "second zoom is instant" is the decoded-section
LRU (zstd level-0 sections ~2-6 KB on disk, decode ~50 us), not a mesh cache. Keep D1's "no mesh disk cache".

## How this changes V2-PLAN's slice order (quality first)
1. V2-0 rig, V2-1 seams **with T6 (1) and (3)** (real-side neighbour bits + shared water function) - the most visible defect first.
2. V2-2 CPU fast refine unchanged (cheap, speeds every later shot).
3. **V2-4 becomes "the one format bump"**: fill plane + T1 `drop` / `pd` + exposed-mean light (T3 rule) + plant / canopy cover aux (T5).
   One `codec::FORMAT` / COMPAT bump instead of three (V2-4, V2-5's mean light, V2-8's plant meta): caches rebuild once.
4. **V2-9 grain (T4) moves up**, right after V2-4: it is small, makes far colour continuous across levels, and saves GPU time.
5. V2-6 crossfade shrinks to "residual dither, band [1, 1.15], non-surface quads only" + the stencil-localized AA option; do it with T1's
   vertex morph in one `lod.wgsl` slice.
6. V2-5 bricks with T3's two resolutions and budget (~120 MB Ultra).
7. V2-10 GPU mesher (T2) **before** V2-3 zoom: zoom's "sharp in < 1 s" depends on it, and it builds T3's bricks.
8. V2-3 zoom / LRU, V2-7 populated seed, V2-8 plants far with T5's cover law, V2-11 tuning.
Risks to settle first (V2-0 can measure both): quad growth from `drop` / `pd` in the merge key (count on FS / DS at levels 1-3), and iGPU
time of one 3D brick fetch per fragment.

## Questions for the user (recommendation first)
1. **Level transitions:** (a) geometry morph (T1) + a thin dither only on walls / trees (b) the planned dithered crossfade everywhere
   (c) both at full width (softest, most GPU time).
2. **Localized AA on the transition pixels:** (a) on by default when no full-screen AA is active (b) an option, default off (c) not needed if (1a) looks clean.
3. **Far grain strength:** (a) histogram-true (same contrast as the real texture) (b) softer (70 %): calmer horizon (c) a slider in Advanced.
4. **Shading memory on Ultra:** (a) ~120 MB two-resolution bricks (b) the planned 512 MB full bricks everywhere (c) follow the GPU tier automatically, no setting.
5. **Seam at the real-chunk ring:** (a) real chunks at the ring cull against the LOD (no walls, small re-mesh when the ring moves) + 8-block water blend
   (b) LK-7's dither band only.
6. **GPU mesher on weak iGPUs:** (a) auto: timed at startup, CPU when the GPU is slower (b) always GPU where supported (c) CPU on integrated GPUs.
