# LOD v2 plan - distant terrain that looks incredible (QUEUE `LOD-V2`, 2026-11-15)

Input: the user's 0.7.13 playtest (`U:/mcwt/reports/playtest-0713-notes.md` L1-L12 + the seam screenshots) and the direction "don't worry so much about the
compute budget (within reason), make it look incredible first, then optimise". Vulkan only; LODs built by each client from seedgen + real chunks
(`lod-client-side`). Builds on `LOOK-PLAN.md` (LK-0..5 landed, LK-6 cards on branch `ada97674`, LK-7 seams on `a3c4d90a`), `GPU-LOD-PLAN.md` (LG-3 landed,
LG-4/LG-6 open), `SEEDGEN-LOD-PLAN.md` (S1 landed). Today's audits (`lod-data-audit-1115.md` packages 1-4, `client-session-audit-1115.md` A-D) land first: V2
slices that touch `mip.rs` / `codec.rs` / `lod_render.rs` start after data package 1 and session package B.

## 1. Diagnosis (each ask against our code)

| ask | what the user sees | cause in our code |
|---|---|---|
| L5 zoom detail | everything ends up full blocks; zooming shows no extra detail | `SelectParams::new` (`mc-lod/src/select.rs`) hard-codes the focal length (540 / tan 35 deg = 771 px: 70 deg at 1080 rows); the GPU walk (`render-vk/src/lod/cull.rs` `Selection`) gets the same number from `PlanInfo`. FOV option, zoom (`zoom::ZoomState::divisor`), sprint FOV and resolution never change the detail. At Balanced (2 px) level 0 runs to 771 blocks, level 1 to 1542: at 80 chunks most land you look at is meshed as full blocks. Sections leave with the next plan (`Layers::unwanted_pyramid`): no cache of finer levels. |
| L6 tiers | visible steps where one level meets the next | (a) mip rule 3 ("any opaque child wins", `mip.rs`): a coarse voxel's top sits up to 2^L - 1 blocks above the ground, so the land jumps up at every level border and the top/side face ratio changes; (b) no crossfade between levels (LK-7 (b) refine fade not built, `lod_fade` does nothing on Vulkan); (c) the shading steps of L11. |
| L7 refine slow | blocky voxels take long to resolve | `lod_render.rs`: `MAX_UPLOADS` 6 meshes and 1 MiB a tick (120 sections/s; a cold 80-chunk fill >= 69 s on uploads alone), 2 `lod-mesh` workers, every ancestor of the pyramid (coarsest first, the whole disc) before any leaf, leaves ordered by horizontal distance only (no frustum, no screen error), re-plan every 16 blocks; seed level-0 nodes cost ~0.45 ms a column. |
| L3 population | seedgen land has no trees, flowers, villages | `lod_seed.rs` header: terrain, surface, formations, strata only ("no caves, ravines, ores, population or structures"); S6 (trees, structures) not built. |
| L9 grass far | ground without plants past the real chunks | LK-6 cards (branch `ada97674`, `lod_plants` was default off, default ON since slice 5 and kept by the user on 2026-11-25) are level 0 only and stop at 3 px a block (257 blocks); the mips drop plants (mip rule 1); the grass side overlay and the far plant-cover tint (LK-6 parts 2-3) were not built. |
| L10 grain | far textures could be cheaper and look as good | LK-2 tier C (tile mean + noise from the tile's 4 x 4 mip) only starts under 3 px a block and runs *after* the trilinear `textureSampleGrad` in the same shader: it adds cost instead of saving it. |
| L11 shading | sand: AO and brightness change in steps | AO only on levels 0-2 (`AO_MAX_LEVEL`, occupancy side data), then none: a hard edge at the 2/3 border; one light value per quad (no smooth light, the real chunks have it); voxel light = max of the group (the mean-light mip was reverted, f8153b77c); plus L6 (a). |
| L2 seam | thin dark line across water; light-blue outline at shallow-water borders; dark gaps at sand terraces | 0.7.13 had the hard cover cut (LK-7 not landed). Ranked hypotheses for V2-0 to confirm with the debug views: water line = a fluid side wall the real mesher draws against the unrendered column at the cover edge, seen through the LOD water (or LOD water sides at a level border); blue outline = mip rule 2 (water wins a group whose top layer has water and no opaque) spreads water over beaches at levels >= 1, plus its side faces at the shore; terrace gaps = level-border slits (LK-7 skirts cover only the top two voxels of a column) or the cover nudge on side faces at the ring line. |
| L1, L4, L8, L12 | fog curves; no seedgen on servers; dark unlit spots; Wonders | L1: LK-7 (d) fog include (branch). L4 / L12: SEEDGEN S3 (`GenInfo`) + S4 and the sampler's `None` configs (separate seedgen lane, not here). L8: V2-0 debug view 11 at the spots; the game-side relight default goes to QUEUE. |

**Why Voxy looks good (public descriptions and its look in the user's shots; ideas only, nothing read or copied):** (1) the level is chosen per frame from the
*real* camera (screen-space error), so zoom and FOV refine on their own; (2) a big GPU-resident geometry cache with visibility-driven loading: what was once
loaded comes back at once; (3) real block states and textures at every level, vanilla's face shading and lightmap; (4) level switches happen near one pixel
a voxel, where they cannot be seen. Its weak points (no AO, solid leaves: its issue tracker) are where our LK-3/LK-5 work already goes further. V2 takes
(1)-(4) and adds what it lacks: continuous shading across levels, surface-true coarse geometry, crossfades, plants and populated seed land.

## 2. Target design

**D1 Detail by the real camera, zoom refines, cached (L5).** Every frame the walk uses `focal = output_height / 2 / tan(fov_eff / 2)` with `fov_eff` the
frame's real vertical FOV (FOV option, zoom divisor, sprint / effects). The CPU plan has two parts: the *base* (today's rule at the unzoomed FOV, pinned
levels >= 3 everywhere) and *view refinement* (nodes inside the current frustum at the current focal; on a zoom press the target FOV is used at once, not the
eased one). A zoomed 4x frustum covers ~1/16 of the disc: level 0 out to ~3000 blocks in that cone is affordable. Sections that leave the plan stay resident
in an LRU (budget = the GPU tier's resident budget, `GPU-LOD-PLAN` 3.7; evict by last-visible frame, never a base node); their data stays in the store on
disk (seed level 0 is cached by stamp), so a second zoom - also after a restart - only re-meshes. No mesh disk cache unless V2-0's time-to-detail shows
meshing > 0.5 s for a zoom view.

**D2 Fast refine (L7).** CPU: uploads paced per frame by bytes (tier: 2-8 MB) and time (0.5 ms), mesh workers = cores / 2 (1..6), priority = screen error
of the node at the current camera, in-frustum first, then nearest; leaves before ancestors outside the pinned base; stale jobs dropped by epoch; seed
workers take the same order. GPU (later slice): a compute mesher per section that yields exactly the quads of `mc_lod::mesh` (sorted multiset equal; CPU
mesher stays as fallback and test oracle): upload the decoded section + 6 face aprons (~4-12 KB), dispatch face masks -> row runs -> 2D greedy per slice ->
prefix count; quads land in a GPU scratch ring, the count is read back frame-late, the CPU allocates the arena range and a `vkCmdCopyBuffer` moves them.
It also writes the section's shading brick (D4). Target: cold 80-chunk fill < 10 s; a zoom view sharp < 1 s after its data exists.

**D3 Surface-true coarse geometry + level crossfade (L6).** *Fill plane*: every voxel at level >= 1 carries a fill byte = fraction of its volume that is
opaque (mean of the 8 children's fills; level 0 = 0 or 255, not stored), a new optional plane in the section codec (zstd: ~1-2 KB a surface section;
`codec::FORMAT`, `MCRS|Lod` VERSION and COMPAT bump, caches rebuild). The mesher puts the top face of a column's topmost opaque voxel at
`y0 + max(fill, 1/16) * size` (quantized to 16ths, part of the merge key) and draws the side strip between two neighbouring tops of different heights, as
the water top does since LK-1: the coarse land sits where the ground is, no jump at level borders. Walls, trees and builds keep "any opaque wins" (only the
top voxel moves). *Crossfade*: where a node refines, parent and children are both drawn while the parent's per-fragment error `e = 2^L * focal / d / q` lies
in [1, 1.4]; the child keeps fragments whose 8 x 8 Bayer threshold (LK-7's, interleaved with the frame index when TAAU is on) is below
`w = smoothstep(1, 1.4, e)`, the parent the rest (exactly complementary, no double blend). A node that becomes ready in view also fades in over 0.5 s
(`w = min(w, age / 0.5 s)`, LK-7 (b), a birth stamp per ready node in the walk's hash). Water: one level only (no dither on blended layers).

**D4 Continuous shading (L11).** Shading is a filtered field in world space: per resident section a *shading brick* 34^3 (1-voxel apron), RGBA4 texels:
R = occupancy fraction (level 0: 0/1, levels >= 1: the fill plane), G = sky light, B = block light (levels >= 1: the mean light of the open children, the
reverted f8153b77c rule, in the same format bump), in a 3D-texture brick pool (2040 x 2040 x 34n texels: 3600 bricks a 34-deep slab, within `maxImageDimension3D` 2048; linear filtering, a 1-texel apron so no bleeding). The fragment
samples the brick at `p + n * 0.5` (world units of the section's voxels): light = G/B through the lightmap (vanilla smooth light is the bilinear mean of the
front cells, which this reproduces), AO = `1 - 0.8 * R` remapped so a level-0 face matches vanilla's corner rule within 2 % (LK-5's CPU mirror as the
test); at coarser levels the same sample is the mean of what the finer level shows, so brightness and AO change with the voxel size, never in a step. LK-5's
occupancy buffer and the per-quad light go; no `AO_MAX_LEVEL`. Pool budget by tier (Ultra 512 MB = ~6.5 k bricks, Low 64 MB): sections over the budget
(farthest first) fall back to the quad's mean value baked by the mesher (the brick's mean over the face), not to flat light.

**D5 Populated seed land (L3).** *Near (levels 0-1, to ~770 blocks):* each seed worker keeps a scratch `World::new(true)` window (the Studio blend-preview
way) of generated chunks with caves; a level-0 node (2 x 2 chunks) is the result of `populate::populate_chunk` for the 3 x 3 populations that write into it
(generation window 4 x 4, reused while the worker walks neighbouring nodes), then voxelized like a real chunk. Trees, flowers, tall grass, lakes, snow, pumpkins
and the 1.6.4 surface structures (village pieces, temples, witch huts via `place_structures`) appear where the real world will grow them, except where an
explored neighbour's population order differs (real data replaces it on arrival). *Far (levels >= 2):* canopy statistics: per biome the decorator's tree
count and height (`BiomeDecorator` constants) give a leaf-top probability per voxel column; leaf voxels at ground + tree height with the LK-3 fill quartile
by density; deterministic per-column hash of (seed, x, z). `SAMPLER_VERSION` 2 (stamp change purges old seed sections).

**D6 Plants to the horizon (L9) and grain far (L10).** LK-6 cards land and reach farther: cards while a plant is >= 1.5 px (514 blocks at 1080p / 70 deg,
by the real focal); level-1 grass voxels get *card clusters* (the mip keeps plant cover quartile + kind in the grass voxel's meta, the mesher emits up to 4
real-size cards per voxel at hashed positions, coverage by quartile); beyond, the top face mixes the plant-cover tint and the tall-grass tile's grain. Grass
side overlay (fancy fringe on the top row of a voxel, LK-6 part 2). *Grain tier:* a separate far pipeline (the cull's distance class) for sections whose
voxels are under N px: no `textureSampleGrad`, no foliage path: the tile mean (flat varying from the vertex stage) times a world-anchored grain from a
pre-baked 8 x 8 *grain layer* per tile (colour-matched: texels drawn from the tile's own palette at its variance), point sampled per block - DH's look with our
real-palette noise. N follows the user's answer (Q4).

**D7 Seam (L2).** LK-7 lands (dithered 2-column band, skirts, fog include) after its PC shots; the V2-0 forensics decide the extra fixes; expected: shoreline
fidelity at levels >= 1 (water wins only if half the group's top layer is water; the fill plane then carries the beach), skirts for every exposed step of a
column (not only the top two voxels), the real side's fluid walls against a column the real renderer does not draw are dropped while `lod` is on
(an extension path, vanilla unchanged with `lod` off).

## 3. Slices (builder lane, Vulkan; own tests + `preland.py --quick` on the VM; pictures by `lod_look_shots.py` on the PC GPU; one `lod.wgsl` builder at a time)

Shot spots: today's S / E / N / W (bench spawn, 100 up) plus new fixed cameras on the bench world, found once by V2-0 from its biome map and pinned in
`SCENES`: **OS** ocean shore, eye 4 blocks above sea level looking across the ring line onto shallow water and beach; **DS** desert sand terraces at 10 up
across the ring line; **FS** forest / plains slope 30 up (level borders visible); **ZF** = FS with zoom 4x; **PL** plains 3 up (grass to the horizon).
Time metric `ttd`: seconds from join until the drawn levels in frustum stop changing (from the LOD log line). Costs: RTX 4060 Ti at 1080p (LOD pass today
0.32-0.56 ms), estimates until measured with `gpu_gate.py` (`--proxy 4k` as the weak stand-in).

| id | what (files) | tests | shots / metric | rough cost |
|---|---|---|---|---|
| V2-0 | Rig v2: new scenes, `--zoom k`, `ttd`, level-border step metric (mean dL across the debug-view-1 level edges), forensics of the 3 seam symptoms and L8 with debug views 3/8/9/11 at OS / DS; findings in the pending file (`tools/scripts/lod_look_shots.py`, `lod_seam_shots.py`, `lod_look_metrics.py`, `client/src/lod_shots.rs`) | metric selftest on synthetic pictures | baseline sheets of all 9 scenes | none in game |
| V2-1 | Seams and water: land LK-7 (shots first), D7 fixes by the forensics, LK-7 (b) fade-in (`render-vk/src/lod/{mod,cull}.rs`, `lod_cull.wgsl`, `lod.wgsl`, `mc-lod/src/{mesh,mip}.rs`, `client/src/` real fluid side path) | mesh units (skirts per step, shoreline rule); headless no-slit scene; band complementarity | OS, DS: water streak count 0, seam step <= noise floor; pans | +0.02-0.05 ms (band overdraw) |
| V2-2 | Fast refine, CPU part (D2 CPU; LG-4): pacing by bytes/ms per frame, workers by cores, screen-error + frustum priority, leaves before ancestors (`client/src/lod_render.rs`, `lod_draw.rs`, `mc-core/src/lod_seed_src.rs` order) | priority order unit; budget per frame unit; existing `lod_view_bench` | `ttd` S/E/N/W 80 chunks: target < 10 s (from >= 69 s); hitch bench p99 unchanged | render thread <= 0.5 ms/frame |
| V2-3 | Detail by the real camera + zoom + LRU residency (D1) (`mc-lod/src/select.rs`, `client/src/lod_render.rs`, `lod_draw.rs`, `render-vk/src/lod/cull.rs`, `lod_cull.wgsl`) | select with focal x4 refines only the cone; LRU never evicts base / visible; GPU walk == CPU rule at a zoomed focal | ZF: dE and std ratio vs truth at 4x; second zoom `ttd` < 0.3 s | memory up to the tier budget; GPU none |
| V2-4 | Fill plane + surface-true tops + mean light (D3 part 1; format bump) (`mc-lod/src/{mip,codec,mesh,section}.rs`, `mc-core/src/{lod_vox,lod_seed}.rs`, `lod_channel.rs` VERSION) | mip fill = mean of children; top face height within 1/16 of the mean ground on a slope; codec round trip; old caches rebuild | FS, DS level sweep 1/2/3: level-border step metric -50 % | quads +30-50 % at levels >= 1; disk +1-2 KB a section |
| V2-5 | Shading bricks (D4) (`render-vk/src/lod/{mod,look}.rs` brick pool, `lod.wgsl`, `client/src/lod_render.rs` brick data, `mc-lod/src/mesh.rs` baked fallback) | CPU mirror: level-0 face shading vs vanilla corner rule within 2 %; level L vs L+1 mean within 3 % on a slope | DS, FS: SSIM 64-512 up, sand step gone; GPU ms | +0.05-0.1 ms; 512 MB pool (Ultra) |
| V2-6 | Level crossfade (D3 part 2) (`lod_cull.wgsl`, `render-vk/src/lod/cull.rs`, `lod.wgsl`) | complementary weights (CPU mirror); no hole with random cameras (the `tests/lod.rs` property test) | FS pans: temporal metric <= truth; level-border step metric | +15-25 % LOD fragments in the bands, ~+0.05-0.1 ms |
| V2-7 | Populated seed (D5) (`mc-core/src/lod_seed.rs`, new `lod_seed/populate.rs`, `lod_seed_src.rs`) | level-0 seed of a node == voxelized `populate_chunk` result of a world generated in the same order (8 seeds, tolerance 0 away from the window edge); canopy stats per biome within 10 % of measured | FS, PL, S/E/N/W: foliage class dE, sky-through-canopy fraction | CPU ~1.5 ms a chunk (3 workers: ~4 s for the 770-block disc); RAM +64 MB a worker |
| V2-8 | Plants far (D6 part 1): land LK-6, card range by real focal, level-1 card clusters (mip meta), grass side overlay, cover tint far (`mc-lod/src/{mip,mesh}.rs`, `lod.wgsl`, `client/src/lod_tables.rs`) | mip plant meta; cluster count by quartile; overlay row | PL, FS: plains dE in 128-512 bands | +0.1-0.3 ms (alpha-tested small quads) |
| V2-9 | Grain tier (D6 part 2): baked grain layers, far pipeline class in the cull, threshold N (`render-vk/src/lod/{tiles,mod,cull}.rs`, `lod.wgsl` or `lod_far.wgsl`) | grain layer mean/variance == tile's; class split unit | S/E/N/W, PL far band: dE, std ratio, pan shimmer | -0.05..-0.15 ms (cheaper far fragments) |
| V2-10 | GPU mesher (D2 GPU; LOD-G2) + bricks built on the GPU (`render-vk/src/lod/gpumesh.rs`, `lod_mesh.wgsl`, `client/src/lod_render.rs` path switch `MC_LOD_GPU_MESH`) | lavapipe: GPU quads == `mc_lod::mesh` for 200 fuzzed sections, bricks == CPU bricks | `ttd` cold 80 / 128 chunks; zoom `ttd` | ~20-50 us GPU a section (~5 % GPU while filling); frees the mesh workers |
| V2-11 | Tuning + user build: thresholds (band width, grain N, card px), contact sheets of the 9 scenes, `gpu_gate` table at 32/80/128 chunks | - | all sheets for the user | - |

**Order (look first):** V2-0 -> V2-1 -> V2-2 (small; makes every later shot faster, may run beside V2-1: disjoint files) -> V2-4 -> V2-5 -> V2-6 -> V2-3 ->
V2-7 (CPU-side, may run beside V2-5/V2-6) -> V2-8 -> V2-9 -> V2-10 -> V2-11. Two working agents at most.

**Shared contracts** (defined by the first slice that needs them, extended in order): the fill plane (V2-4: byte per voxel at levels >= 1, mean of children,
a new optional codec plane, absent = derived from the representative voxel); the shading brick (V2-5: 34^3 RGBA4, apron rule = LK-5's, pool slot in section-table word 13
replacing the occupancy offset); the crossfade weight (V2-6: `w(e)` and the Bayer index shared with LK-7's band, CPU mirror in `look.rs`); the real focal
(V2-3: `PlanInfo.focal_px` per frame from the projection, the plan's base focal separate).

**Settings.** No new switch for the look work (user decision 7, LOOK-PLAN). `lod_quality` keeps its rows (meaning: px at the real camera). `lod_plants`
default by Q3. Lossless or dev-only paths get `MC_LOD_*` knobs, no row: `MC_LOD_GPU_MESH`, `MC_LOD_XFADE`, `MC_LOD_BRICKS`. Seed population follows
`lod_seed` (no own row) unless V2-7 measures > 2 ms a chunk on the bench PC class, then a `lod_seed_populate` toggle (default on).

## 4. Questions for the user (recommendation first)

1. **Detail at normal view (zoom always refines to full blocks):** (a) a voxel at most 2 px at your real FOV and resolution (b) 3 px, Voxy-like: fewer full
   blocks, faster fill (c) 1 px: full blocks to the horizon, most memory.
2. **Trees and plants on unexplored land:** (a) exact vanilla population near (trees where they will really grow), statistical canopies far (b) statistical
   everywhere ("the right forest, not the same trees"), cheaper.
3. **Distant Plants (`lod_plants`) default:** (a) on (b) off.
4. **Far texture:** (a) colour-matched grain where a block is under 3 px, real textures nearer (b) grain from 6 px: faster, DH-like earlier (c) filtered
   textures to the horizon.
5. **Distant terrain meshing:** (a) on the GPU where it is supported, CPU as fallback (b) CPU only.
6. **Level transitions without TAAU / SMAA:** (a) dithered crossfade always (b) crossfade only with TAAU / SMAA on, hard switch otherwise.

## User answers (2026-11-15, questionnaire)
1. Normal-view detail: 2 px at the real FOV.
2. Seed-built land: real vanilla population near, statistical forests far.
3. Distant Plants: default ON.
4. Far texture: grain below 3 px, real textures nearer.
5. Meshing: on the GPU with the CPU as fallback.
6. Level crossfade: always (also without TAAU/SMAA); user idea: a localized AA option applied only to the crossfade areas for players who don't want full-screen AA.

## User answers, round 2 (2026-11-15, on BEST-LOD-TECH.md by Fable)
- Level transitions: morphing columns (T1) + thin dither for walls/trees only.
- Localized AA on transition pixels (stencil bit): ON by default when full-screen AA is off.
- Far grain: histogram-true (T4).
- Shading memory at the top setting: automatic by GPU tier (T3 two-resolution ~120 MB vs full 512 MB).
- Ring seam: real edge chunks cull against the LOD + one shared water shader with an 8-block alpha blend (T6).
- iGPUs: weak integrated systems will NOT use the standard LOD at all - do not plan or write for them. Their path is the separate small server-hosted LOD (6-16 chunks), not a priority. So the GPU mesher (T2) targets discrete GPUs; CPU fallback only for machines without the needed features.
- User idea: speed up LODs with fast occlusion culling of population and LOD refining for chunks hidden behind terrain (e.g. behind a mountain): refine/populate visible regions first, defer hidden ones.

## User answers, round 3 (2026-11-15, on LOD-TECH-2-HORIZON.md, T7 horizon field by Fable)
- Hidden land behind terrain: deferred until nothing in view is waiting (everything still loads in the end); never culled or evicted.
- Look-ahead behind crests: standard (~2 degrees under the horizon + 9 blocks of movement).
- Underground (user: "for you to figure out"), coordinator decision: keep refining as if on the surface above, but at a reduced worker budget while underground (the user is CPU-bound; the game comes first), so LODs are ready on surfacing.
- T7 slots in as V2-2b (after V2-2, before V2-7 population and the GPU mesher).

## User answers, round 4 (2026-11-16, on lod-seamless.md by Fable)
- Plants past the seam: real plants in the first ~96 blocks of LOD, grass tint beyond.
- Far caves: sealed from level 2 (no black holes far away; mouths appear up close).
- Last real chunk: may ramp to LOD light/water shading over its last 16 blocks (seam invisible).

## User answers, round 5 (2026-11-21, playtest 0.7.18 note L-g)
- **Leaf depth by distance.** Near LOD trees show see-through leaves (fancy-leaves style: gaps with real leaves behind them) N layers deep instead of the solid one-voxel leaf shell: **N = 4 at the nearest LOD level (level 0), then 3, 2 and 1 farther out** (levels 1, 2, 3 and up; level 3 and up stay the plain shell). Built in LOD-PT0718-B (`mc_lod::mesh::leaf_layers`, `lod.wgsl` `LEAF_OPEN_SCALE`).

## User answers, round 6 (2026-11-24, V2-6b level crossfade numbers)
- **Level crossfade strength: "Have a slider".** Graphics > Distant Terrain > **Level Blend** (`lod_fade_band`, 0-30 % in steps of 5, default **10 %**, live): the band
  ends at parent error e = 1 + percent / 100 (10 % = e 1.1, the light strength inside the ~0.1 ms budget; 25 % = e 1.25, about -27 % level pops for +0.3 ms
  on the RTX 4060 Ti at RD 32). 0 % = the hard switch (pixel-identical to the walk without the band). Measurements: `docs/decisions/pending/lod-v2-6b.md`.

## User answers, round 7 (2026-11-24, lod-look-audit finding 5)
- **Distance haze (LOD-HAZE), in-game graphics option `lod_haze`, default OFF.** When on: a soft aerial-perspective haze starts at the edge of the real chunks and ramps outward toward the sky/fog
  colour (the fog colour lane already follows day/night/weather and the biome atmosphere), replacing the hard pale band at 75 % of the LOD distance; off = pixel-identical to before.
  Formula: `0.8 * t^2`, t = blocks beyond the real edge / span to the fog end (about 20 % halfway; `lod/look.rs haze_amount`). Uniform lane: `Frame.ray0.w` (`dither.w` is the Level Blend's TAAU threshold offset). Live, ~0 GPU (a few ALU in the LOD fragment).

## User decision 2026-11-25 (settings audit)

The user answered: "(1) duplicates: keep one each - drop potion_particles and far_block_particles toggles (slider 0 % = off, map an old `off` to 0 %), drop our `clouds` row (vanilla Clouds does it), drop `uncapped_fps` (Max FPS Unlimited + a vsync switch); (2) one "Fade In" switch for both real chunks and LOD pieces, default ON (old configs: either key on -> on); (3) hide `sonar_block` until SN-3 (FileOnly); (4) keep today's defaults (vk_gpu_pose on, lod_plants on, modern_stats_screen on; entity_parallel stays off) and fix the design docs to match."

For this plan: `lod_fade` ("Terrain Fade-In") is gone; the one Fade In switch is `chunk_fade_in` (Video > Details, "Fade In", default on) and the LOD walk reads it too (`lod_cfg`: `fade_in` follows `lod` and `chunk_fade_in`). `settings_migration` 2 folds an old file: on when either old key was on, `chunk_fade_in=off` only when both were off. `lod_plants` stays default on.

**Correction, user 2026-11-25 (verbatim, LOD-FADE-ONLY):** "the dithering should be exclusively for LOD terrian not native terrain, cause it seems like random chunk updates make the game redeitehr and load in random chuncks that typically would just insta refresh with no visisasble change". So the "Fade In" switch (`chunk_fade_in`, default on) drives ONLY the LOD birth fade; real (native) chunks never dither or fade (not on a remesh, not on first load; they appear at once like vanilla). The real-chunk fade path is cut from the switch (`apply_fade` always hands the native terrain 0 s); `chunk_fade_time` is unused (FileOnly, still parsed). An old `chunk_fade_in` value keeps parsing and now only means the LOD fade.

## User decisions 2026-11-25 (LOD load order and stand-in; diagnosis `U:/mcwt/reports/lod-0721-diag.md`)

**These replace the 2026-11-19 rule "nearby LODs invisible until they are resolved to more detail than the big blocks" (LOOK-PLAN.md answer 6).**

- **Stand-in = "Yes, never a gap".** A node with unready children draws its finest ready ancestor at any level, with the existing birth dither, until the children are ready.
  Built: `CullPass::too_coarse` / `lod_cull.wgsl too_coarse` are off (`Selection::hide_coarse` false; `MC_LOD_HIDE_COARSE=1` brings the old rule back for an A/B).
- **Near detail = "Quick land, then details".** Each near ring is first drawn from the quick statistical land (the existing `lod_seed_populate=off` making), then the
  populated version (trees, structures) replaces it with the fade when ready; no ring waits for population. Built: one populating seed source makes level 0 and 1 nodes in
  two passes (`SeedSource::want_modes`), the populated pass sorts `POPULATE_LAG` (2) rings further out.
- **Load order.** Ring priority key `(ring, in_view_first, level_finest_first, distance)` for seed asks, mesh jobs and uploads; one cheap coarse base (level >= 4) first;
  a ring starts when the previous is >= 95 % ready (local seed only; a server round trip is not gated); the horizon class and "behind" only reorder inside a ring;
  the asks are no longer capped in pyramid order (the whole plan is ordered, then cut). Code: `client/src/lod_order.rs`, `LodView::seed_asks`, `prio_of`.
- **No fade-in, dither only for level swaps (user 2026-11-25, verbatim):** "btw i dont even want dithering for chunks loading in, not even lod chunks, dithering is only for trasitioning existing chunks into different levels of detail, not for when they render in the first time, othewise its very distractiong on the horizon".
  Built: no node fades in on its first draw (no `ROLE_BIRTH` is emitted, a stand-in included); a group of children crossfades over its stand-in only when the stand-in was drawn
  at least `SWAP_MIN_MS` (300 ms) before the group's youngest child (so a cold fill, where parent and children arrive together, shows no dither); the distance crossfade
  (Level Blend) is unchanged and the swap fade follows the Level Blend slider (0 = hard switch). `chunk_fade_in` ("Fade In") has no job left: `Shown::FileOnly`, still parsed, ignored.
  Open: quick land -> populated version of the same node is an instant mesh swap (a crossfade needs both versions drawn at once: LOD-ATOMIC's keep-old-until-new is the base).

## User decision 2026-11-25 (LOD-SNOWGRASS: near plants)
User (verbatim): "in near lods its probably cheap enough just to render the whole tall grass". So the near LOD draws the real plants as the real chunks do (the two crossed quads of vanilla's
`drawCrossedSquares`, the plant texture, the biome tint, vanilla's position jitter): the plants' band (`look.rs` `BAND_FULL` / `BAND_END`) is 128 / 160 blocks past the real chunks' edge (was 64 / 96),
so the real-chunk -> LOD edge shows no change in the stretch where a plant is many pixels. Levels 1 and 2 (plant marks of `mip.rs` rule 12) draw a tuft per marked voxel, the cheaper form for where a
single plant is under a few pixels; no birth fade (the existing level crossfade carries the cards). Cost: see `docs/decisions/pending/lod-snow-grass.md`.
