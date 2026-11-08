# GPU-PLAN - put as much of the client as possible on the GPU (plan, 2026-11-06)

User 2026-11-06: "if we put as much of the game as possible on the GPU that would be huge for performance". This plan ranks what is left to
move, for the user's target: **weak integrated GPUs** (`target-weak-igpu`), where the CPU and the GPU share one power budget and one memory bus,
so moving CPU work onto the GPU only pays when the GPU has room, and doing less GPU work pays every time. PC only, no VM jobs. Vulkan
(`crates/render-vk`) only; the GL renderer (`crates/render-gl`) keeps the CPU paths. Every item is a switch with the current path kept.

## 0. Where we start (what is already on the GPU)

Much of the user's list already shipped; this plan does not propose it again:

| already done | what it does | source |
|---|---|---|
| VK11 `gpu_culling` | frustum + facing buckets of the native terrain in compute, `vkCmdDrawIndexedIndirectCount` per region | `terrain/gpucull.rs`, vk11-gpu-culling.md |
| SOD-7 | blended translucent pass compacted on the GPU in the game's order | `terrain/gpuorder.rs` |
| `vk_gpu_occlusion` | two-phase box-raster occlusion of opaque terrain sections (default on, 3-px tie accepted) | `terrain/occlude.rs`, gpu-occlusion.md |
| SOD-19 / VK10 | region classifier for vanilla's cull flags; region octree | `region_cull.rs`, `terrain/octree.rs` |
| N1 / N1b / N1c / SOD-16 | entity and block-entity model parts drawn as instances, native part matrix stack, bindless, indirect batches | `render-vk/src/entities/` |
| VK12 | particles drawn as instanced billboards (simulation stays on the CPU) | `render-vk/src/particles/` |
| SOD-20 / SOD-22 | cached fancy clouds with a vertex stage; sky drawn after the terrain | `emu/cloud.rs`, `emu/sky.rs` |
| LOD L3 / L4 / G6 / G1 | greedy LOD meshes, GPU level selection + cull + `drawIndirectCount` (0.04 ms CPU at 80 chunks), face culling (55 % of vertices), box-raster occlusion (GPU 0.42 -> 0.28 ms) | `render-vk/src/lod/`, lod-l4.md |
| C2 / C3 / C4 | animated mips cached; block-entity list + hidden skip; hidden item frames skipped | ROADMAP.md |

**What the numbers say.** The user's PC (RTX 4060 Ti, 2560x1440) is **main-thread bound**: GPU 0.46-1.17 ms a frame, render thread 1.0-1.2,
main 4.1 ms (ROADMAP "What the records say"). A weak iGPU (UHD 620 / Vega 8 class: about 1/30-1/50 of the RTX's shader rate, 1/10 of its bandwidth)
turns the same 0.5-1.2 ms into an **estimated 8-30 ms**: there the GPU is the limit, and the biggest GPU cost at long view distance is terrain
vertices. So the ranking below is: (1) draw far terrain with far fewer vertices (the LOD ring), (2) take CPU work off the main thread that the GPU
can absorb for free (instancing that is already batched), (3) the rest is small. Estimates are marked "est."; GP-0 turns them into numbers.

**No weak iGPU on the PC.** The PC has a Ryzen 9 5950X (no iGPU) and the RTX only (checked 2026-11-06). Gates need either a machine with an iGPU
(decision D1) or a proxy: the RTX with locked low clocks (`nvidia-smi --lock-gpu-clocks` / `--lock-memory-clocks`, admin) at 1080p, read in GPU ms
per pass. The proxy reproduces "GPU-bound", not UMA's shared bandwidth; say which one a number comes from.

## 1. Ranked table

Gains: main-thread ms per frame on the user's PC ("CPU"), and GPU ms ("GPU", est. for a weak iGPU at 1080p unless a measured RTX number is given).
Size: S < 1 day of a builder, M 1-3 days, L a week+. Risk is about the picture and behaviour, not effort.

| # | item | CPU gain | GPU gain | risk | size | needs | test |
|---|---|---|---|---|---|---|---|
| 0 | **GP-0 GPU ms per pass in the flight record + the iGPU gate rig** (C13 of ROADMAP) | 0 | 0 (measures) | none | S | - | n/a (marks only; `MC_GPU_PASS` already exists as a profiling mode) |
| 1 | **GP-1 LOD ring**: real chunks to N, full-resolution L0 LOD past N, seamless; auto N from GPU ms; server LOD past its view distance | cull 0.13-0.17 -> ~0.02; window re-sort spikes 1.2-1.6 -> ~0.1 ms; mesh workers -80 % at RD 32, N 8 (est.) | terrain GPU -40..75 % at RD 24-32 with N 8 (est.; LOD 80 chunks costs 0.28 ms on the RTX after G1) | med (look at the seam) | L (R1 M, R2 M, R3 M-L, R4 S, R5 = LOD L5) | GP-0 for R4; LOD L4/G1 (done) | visual: seam shots A/B/heatmap + pans; exact parts unit-tested (ring off byte-identical, cover never opens a hole, corner light = real mesher) |
| 2 | **GP-2 Block entities, Flywheel style**: chests / trapped / ender (BE-1), signs + skulls (BE-2), resident GPU instances (BE-3) | est. 1-3 us -> 0.1-0.3 us per drawn chest: -0.3..1.0 ms with 300-500 chests in view; signs more (text) | ~0 | low-med (ghosts: excluded by construction, 2.2) | M + M + M | C3 (done) | BE-1/2 lossless: command-stream byte compare + `MC_GFX_DIFF`; BE-3 visual (frame-compare with a pixel budget); ghost stress test |
| 3 | **GP-3 Entities**: C8 parallel prepare (identical), then E-2 pose on the GPU (part matrices in the vertex stage) | visible farm 1.1-1.7 -> ~0.5 (C8), -> ~0.2 ms (E-2, est.) | +0.05 ms (E-2) | med | L + M | C8 before E-2 | C8 lossless (`MC_GFX_DIFF`, farm_repro); E-2 visual (FMA: not byte-equal) |
| 4 | **GP-4 Terrain culling remainder**: T-1 resident-table cull of the opaque / depth passes (no per-pass CPU list), T-2 one Hi-Z pyramid for terrain and LOD (replaces the box raster's scope break), T-3 SIMD vanilla flags (C11) | -0.1..0.25 ms (x2-3 on a laptop CPU) | T-2: one pipeline drain less a frame; unknown until GP-0 | low-med (coplanar ties, as `vk_gpu_occlusion`) | M + M + S | GP-0 | T-1/T-3 lossless (flags / commands vs the reference); T-2 `MC_GFX_DIFF` like gpu-occlusion |
| 5 | **GP-5 Weather on the GPU** (rain / snow columns as a cached mesh + vertex stage, `cloud.rs` style) | -0.1..0.3 ms while raining (est.; `w_weather` names it) | ~0 | low | S-M | - | lossless: the CPU twin (`reference`) byte compare, rain scenes |
| 6 | **GP-6 iGPU memory path**: UMA arenas written in place (no staging copies) for terrain / LOD / entity uploads; animated sprite frames copied GPU-side from resident strips | streaming upload time; 0 on discrete | bandwidth on UMA (est. -0.2..1 ms on streaming frames) | low | S-M | GP-0 / D1 to measure | lossless (same bytes; existing upload tests) |
| 7 | **GP-7 GPU meshing of LOD sections** (LOD-G2) | LOD fill CPU (80 chunks took 6 s on 3 threads); frame ms ~0 | **costs** GPU ms on the iGPU | med | L | GP-1 | lossless: quads equal `mc_lod::mesh` quad for quad |
| 8 | **GP-8 GPU particle simulation** | 7 us in the user's record | - | high (not identical) | L | - | **not proposed now** (see 3) |

**Order of slices:** GP-0 (S, first, unblocks the gates) -> GP-1 R1 and GP-2 BE-1 in parallel (two agents, pace rule) -> GP-1 R2 -> GP-2 BE-2
-> GP-1 R3, R4 -> GP-4 T-1 / T-2 -> GP-3 C8 (ROADMAP) -> GP-5, GP-6 -> GP-1 R5 with LOD L5 -> GP-2 BE-3 / GP-3 E-2 if the user takes the
"visually lossless" tier (D3) -> GP-7 only for discrete GPUs.

## 2. Items

### GP-0 - GPU ms per pass, always on, and the gate rig (S)
**What.** Two timestamps a frame are already written (`gpu` column, `frame.rs` `gpu_timer`). Add marks at the boundaries that already exist
(the native terrain pass, LOD pass, entity flush, particles, translucent, post / present) so the flight record gets `g_terrain`, `g_lod`,
`g_ent`, `g_part`, `g_water`, `g_post` columns without the extra flushes `MC_GPU_PASS` causes (mark only at points where the emulator flushes
anyway). A `gpu_budget` helper (median of the last 120 frames) feeds GP-1 R4. **Rig:** `tools/scripts/gpu_gate.py`: fixed cameras on the bench world
(RD 12/16/24/32, `perf-bench-high-rd`), A/B interleaved, GPU ms per pass, at 1080p, on the device `MC_VK_DEVICE` names (an iGPU when D1 gives
one, else the clock-locked RTX proxy, recorded in the output). **Test.** Marks change no picture (screens harness unchanged).

### GP-1 - LOD ring (L, in five slices)

**Idea.** With `lod` on, the terrain passes draw real chunk meshes only to N chunks (Chebyshev distance of the column from the player's column);
from N outwards the existing LOD pass draws level 0 (1 voxel = 1 block, greedy merged, baked light) and the coarser levels further out. The
other things a loaded chunk shows (entities, block entities, beacon beams, particles) are drawn as now: in ring mode the client still holds the
chunks the server sends; only their terrain mesh is replaced. N is a setting (R1) or picked by GPU ms (R4).

**What the server does (and what it must not).** The server already never loads, ticks or tracks the far ring (`mc_net::far_ring`: chunks past
its `view-distance` read from the save, never in a world). Inside its view distance it must keep loading and ticking every chunk (mob spawning,
crops, redstone are game rules; behaviour stays identical), so an N below the server's view distance is client-side only: the chunks still
arrive, the client keeps them, and draws them as LOD. **R5** replaces the far ring's chunk packets with LOD sections for LOD clients (`MCRS|Lod`,
LOD plan L5): fewer bytes, no client `Chunk` and no real mesh past the view distance. A per-player "simulation distance" that would let the
server tick less for an iGPU player changes the game; it is decision D4, not part of this plan.

**Slices.**
- **R1 (M) the ring from the client's own chunks** - spec in 4.1.
- **R2 (M) smooth light and ambient occlusion at L0**: per face corner the colour and lightmap value the real mesher's smooth-lighting routine
  gives (the port of `renderStandardBlockWithAmbientOcclusion`, called on a block view over the voxels: L0 voxels hold id, meta, sky / block
  light and biome, also for air), so the numbers are the real mesher's by construction. The greedy merge only joins faces whose four corners are
  equal (uniform) and equal across the run; non-uniform faces stay 1 x 1 with four corner values (a second 12-byte stream per quad, only for
  them). Flat-lit when the client's smooth lighting is off (the real mesher's flat path, the same rule). Exact for full cubes: a unit test meshes
  a chunk both ways and compares, face for face, the corner values with the real mesher's vertices.
- **R3 (M-L) detail at L0**: within a detail distance D (default N + 8 chunks or the 2-px rule, whichever is nearer), the blocks that are not
  full cubes (plants, torches, fences, slabs, stairs, snow layers, rails, panes, bars, vines, lily pads, cactus, crops, carpets, ladders, doors,
  fire, redstone) are meshed by the **real mesher** on the voxel block view and drawn by the native terrain pipeline (the same 28-byte vertices,
  section-relative); fluids: the real fluid renderer's corner heights (uniform still tops merge); fancy leaves: faces between leaves kept and
  cutout-tested, as vanilla's fancy rule. Beyond D the current L0 rules stay.
- **R4 (S) auto N** (`lod_ring_chunks` = Auto): a controller on GP-0's `g_terrain + g_lod` median: target = 70 % of the frame budget at the
  user's fps limit (or 60 fps when uncapped); over the target for 2 s -> N - 1, under 50 % for 5 s -> N + 1; at most one step per 3 s, never
  while chunks stream in, between 4 (block entities' 64-block range stays real) and the render distance. Real meshes are kept to N + 2, so a
  step out is instant and a step in is free.
- **R5 = LOD L5** for LOD clients past the server's view distance (the LOD plan's protocol, rate limits, invalidation); the far ring stays for
  clients without `lod`.

**Making the seam invisible** (sources of difference at the real / LOD boundary, and where each is closed):

| source | today's L0 | fix | slice |
|---|---|---|---|
| smooth lighting + AO (vanilla default Maximum) | flat light per face | real mesher's corner values, uniform-only merge | R2 |
| biome colour blend (3x3 vanilla, the user's blend 5) | the voxel's own biome | the client's `biome_blend` colour per block, a per-section colour palette in the quad's tint byte | R1 |
| still water height | top at y + 1 | vanilla's still height (8/9, as the fluid mesher's f32), shore corners in R3 | R1 / R3 |
| plants, torches, slabs, stairs, fences, snow layers, rails, vines... | dropped / cubes | real mesher output within D | R3 |
| fancy leaves | faces to non-leaves only | vanilla's fancy rule + cutout | R3 |
| texture sampling of merged quads (mip level, block edges) | world-space tiling | `textureGrad` with the unwrapped coordinate's derivatives, same sampler, aniso, mip count as the terrain | R1 |
| lightmap (day / night, block light) | the shared lightmap | same texel centres and filter as `terrain/vertex.rs` (one helper) | R1 check |
| fog | the moved-out real fog | the same fog mode (linear / radial) and `fog_curve.rs` maths in both shaders | R1 check |
| T-junction sparkles (big quad next to small ones) | - | measured in the pans; if seen, a 1/64-block overlap of merged quads under the cover mask | R2 |
| connected textures (`ctm`, default on), Shine tint | not in LOD | LOD reads the CTM tile for glass where it is uniform; Shine's tint applies to the lightmap both use | R3 |
| things that are not terrain (entities, block entities, beams) | n/a | unchanged in ring mode: the client keeps the chunks | - |
| dynamic lights (held torch) | n/a | within 15 blocks only; N >= 4 keeps them on real terrain | - |

**Judging it.** `tools/scripts/lod_seam_shots.py` (new, PC GPU, screens-harness style, extends `lod_shots.rs`): per scene and camera three
pictures, (A) ring off, all real to R; (B) ring on, N; (C) |A - B| x 8 as a heat map, plus numbers: changed pixels and mean / p99 colour
difference inside the band mask (pixels whose depth is past N), and outside it (must be 0). Scenes: plains noon, birch / oak forest, ocean shore,
mountain with overhangs, village at night (block light), snowy taiga, swamp (blend), desert (sand / cactus); cameras looking across the seam at
N = 4, 8, 12. Pans: 9 frames a block apart along the seam (sparkles, pops) as a strip. The user decides from the side-by-side PNGs
(`graphics-crossroads-screenshots`); the numbers track progress R1 -> R2 -> R3.

### GP-2 - Block entities, Flywheel style (M + M + M)
**The ghost lesson** (q3-block-entity-ghosts.md): the old renderer paired chests by comparing block ids every frame, and a removed chest told no
neighbour; the fix reads pairing from the entity (`chest_update_shape` / `neighbors` / `chest_type`) on vanilla's schedule (`update_chest_shapes`
in the renderer's loop order, the lid in the client tick). The design keeps three rules:
1. **One function computes what a block entity looks like** from its own state: `chest_visual(view, entity, pos) -> Option<ChestVisual>` (kind from
   `chest_type` / the block as today, neighbours from the entity, facing from the metadata the current renderer reads, christmas, lid progress
   pair, partial tick). The GL path and the fast path both consume it, so they cannot disagree.
2. **The draw set is decided every frame by the current list** (C3's nearby list, the same skip / dry / draw verdicts, the same order). A cache
   only memoizes derived data; nothing is drawn because it is in a cache. A leftover cache entry cannot be drawn, so a ghost needs a wrong
   `chest_visual`, which the GL path would show too.
3. **State changes on vanilla's schedule only**: `updateShape` where the renderer calls it, lid in the tick, removal through `chest_mark_removed`,
   chunk unload and full chunk packets clearing the column's entries.

- **BE-1 (M, lossless)**: chests, trapped chests, ender chests: a native emit that writes the part instances (lid, knob, bottom) straight into
  N1's batch with the same matrix operations (N1b `mstack`), instead of going through the GL calls. Spec in 4.2.
- **BE-2 (M, lossless)**: signs (the text: glyph quads per sign recorded once and replayed while the key - lines, edit row, font, light, dynamic
  light raise - is unchanged, as C10's HUD cache), skulls (static native emit), enchanting-table book and beacon beams stay on the current path
  (they animate every frame), moving pistons stay (short-lived). Item frames / paintings are entities: C4 (done) + ROADMAP C4c (static draw cache).
- **BE-3 (M, visually lossless, D3)**: Flywheel proper: per block entity a resident GPU instance (position, facing, model kind, texture index,
  light, lid prev / current) updated only when its visual changes; per frame the CPU uploads the camera and the frame's draw mask (from rule 2)
  and the vertex stage composes camera x world x part. Zero CPU per unchanged chest, but the GPU's matrix products are not the CPU's (FMA,
  order), so vertices move by ~1 ulp: gated by a frame-compare with a pixel budget and the user's call, default off.

### GP-3 - Entities (L + M)
C8 of ROADMAP (parallel prepare on a worker pool, merged in draw order) is the identical route and comes first (**done**, `entity_parallel`: ROADMAP C8 result, `docs/decisions/pending/gp3-c8.md`). **E-2**: for `skip_safe` mob kinds,
upload per entity the pose numbers (angles, the `MathHelper.sin` table values, scale, colour, light) and compose the part matrices in the vertex
stage; the CPU skips the model walk. Not byte-equal (FMA, operation order: the same reason `cloud.rs` makes its products on the CPU), so a switch,
default off, frame-compare + user (D3). GPU occlusion of entities stays rejected (2-3 frames late; PERF-ENT-FARM).

### GP-4 - Terrain culling remainder (M + M + S)
- **T-1** The opaque and depth-only passes cull from the resident section table on the GPU (as LOD's `cs_cull` does) instead of a CPU list
  filtered and uploaded per pass; the CPU uploads only table changes. The picture is the same (vanilla's list is a superset of the truly visible
  sections: its staggered flags keep leaving sections up to 16 frames; a section outside the frustum draws nothing), except coplanar ties
  between sections whose order changes (as `vk_gpu_occlusion`'s accepted 3 px; same gate). The translucent pass keeps the game's list (its
  order is vanilla's stale `sortedChunks` order) but uploads it only when it is re-sorted. **Vanilla's cull flags stay on the CPU** (they order
  the mesh updates); T-3 (C11 SIMD) makes them cheaper.
- **T-2** One Hi-Z depth pyramid per frame (compute, ~0.1 ms at 1080p, est.) shared by the terrain occlusion and LOD-G1 (its open item), testing
  boxes against the pyramid in the cull compute instead of the box raster, which needs a rendering-scope break (a pipeline drain) per pass. Only if
  GP-0 shows the drain costs on the iGPU; the box raster stays selectable.

### GP-5 - Weather on the GPU (S-M)
`renderRainSnow` builds up to 21 x 21 columns of quads every frame from the precipitation heights, a per-column `Random` seeded by position, and
the time. As `cloud.rs`: the column mesh made on the CPU when the camera column or the heights change (with the seeded draws, the same `f32`
products), the time scroll in a vertex stage with the same operations; `reference` is the CPU twin and the fallback. Lossless by the byte
compare. Measure `w_weather` first (the stage exists since 0.6.33).

### GP-6 - iGPU memory path (S-M)
On a UMA device (`caps.device_local_host_visible_bytes` covers the heap) write terrain, LOD and entity arenas in place (mapped), skipping the
staging buffer and its copy; animated sprite frames (C2's cached chains) kept on the GPU as strips and copied with `vkCmdCopyImage` instead of
uploaded. Same bytes; measured on D1's machine (no effect on the RTX).

### GP-7 - GPU meshing (L, later)
LOD-G2 (compute greedy mesher, equal to `mc_lod::mesh` quad for quad) helps the LOD fill on discrete GPUs; on an iGPU it moves work from idle CPU
cores to the busy GPU, so it is off there (auto by device type). **GPU meshing of normal sections is not proposed**: the real mesher is
vanilla's block renderer (~40 render types, smooth light, fluids) and must stay byte-equal; in a shader that is an XL port that makes the iGPU
slower.

## 3. Not proposed (and why)
- **GPU particle simulation (GP-8).** Particles collide with the world (`moveEntity` against block boxes: the world would have to live on the GPU)
  and draw from `Random` per tick; on the GPU the numbers differ and some particles would move differently. Cost today: 7 us a frame in the user's
  record (C12 is the identical CPU route). Worth it only for a future "many more particles" extension with its own look.
- **GPU light propagation.** The client's light feeds the mesher and entity brightness; vanilla's queue order and limits shape the result, which a
  parallel flood fill does not reproduce.
- **Vanilla's cull flags or entity visibility from GPU results.** Read back 2-3 frames late; the mesh update order and the first frames of an
  entity coming into view would change.
- **Sky and clouds.** Sky: display lists, drawn after the terrain (SOD-22). Clouds: cached (SOD-20). Nothing left worth a slice.
- **The double translucent pass** (depth then colour, `w_water`): it is what gives vanilla's water look; one pass changes the picture.

## 4. First slice specs (ready to brief a builder)

### 4.1 GP-1 R1 - the LOD ring from the client's own chunks (M, builder, Vulkan only)
**Settings** (`crates/mc-settings/src/registry.rs`, Distant Terrain page, `.needs("lod")`, Live): `lod_ring` toggle "Full Detail Ring"
(default **off**: `lod` itself is off by default; the user decides), `lod_ring_chunks` slider 2..32 "Full Detail Distance" (default 8; R4 adds
Auto). Vanilla-style text, no hint unless the hint option is on (`extensions-vanilla-text`). Regenerate `docs/ref/SETTINGS.md`.
**What, in order.**
1. **Draw filter.** With the ring on and N < the effective render distance, the terrain passes' list (`crates/client/src/terrain_sink.rs`
   `SectionDraw` lists, built in `render_world.rs`) keeps only sections of columns within N (Chebyshev) of the player's column, **and** keeps any
   column beyond N whose LOD node is not ready yet (no hole while the LOD fills). Vanilla's window, flags and mesh queue are unchanged in R1.
2. **Meshing.** The mesh queue (`mesh_queue.rs`) does not build real meshes for columns beyond N + 2; meshes beyond N + 3 are freed (hysteresis,
   so walking back and forth does not churn). Sections that re-enter N + 2 are queued in the normal order.
3. **Cover mask** (`lod_draw.rs` `cover` / `cover_rect`): covered = within N and all sections meshed + uploaded (today: the window cut to what
   the server sends). Property test over random player moves and N changes: a column is always drawn by exactly one of the two (no hole, no
   overlap), given the LOD readiness and the real meshes the test controls.
4. **Ingest** (`mc-core/src/lod_ingest.rs`, `lod_client.rs`): with the ring on, live chunks beyond N - 2 are voxelized when they arrive (not at
   unload / after 30 s); a block change or light change in such a chunk re-voxelizes its L0 section within 0.5 s (coalesced per section, nearest
   first), its mips follow. Test: the re-voxelized section equals `voxelize` of the edited chunk.
5. **Look fixes in the L0 mesh** (`mc-lod/src/mesh.rs`, `render-vk/src/lod/`, `shaders/lod*.wgsl`): (a) per-section colour palette of the
   blended biome colours (`crates/client/src/biome_blend.rs`, the user's blend radius), the quad's tint byte indexes it; merge only equal colours;
   (b) still water top at the fluid mesher's still height (the same `f32`); (c) `textureGrad` with the unwrapped block coordinate so merged
   quads take the per-block quad's mip level and show no lines at block edges; (d) check (and test) that the LOD shader's lightmap lookup and fog
   mode / maths are the terrain's (`terrain/vertex.rs`, `fog_curve.rs`), one shared helper where they differ.
6. **Seam harness** `tools/scripts/lod_seam_shots.py` + `lod_shots.rs` scenes as in GP-1 "Judging it" (start with plains noon, forest, ocean
   shore, village night at N = 8); output side-by-side PNGs + heat maps + the numbers under `U:/mcwt/reports/gp1-r1-shots/`.
7. **Measure** (PC, `perf-bench-high-rd`): flight records at RD 24 and 32, ring off vs N = 8, same camera path: main ms (`cull`, `w_update`,
   `terrain`), `gpu` (and GP-0's columns if landed; else `MC_GPU_PASS=1`), mesh-worker busy, client RSS, GPU memory. A table in the report.
**Must hold.** Ring off (and `lod` off) = byte-identical to today: no changed path (screens harness and existing tests unchanged). No server change.
GL renderer: the ring settings are hidden / ignored. **Not in R1:** smooth light / AO (R2), detail blocks, leaves, shore water (R3), Auto (R4),
server LOD (R5). **Files:** `terrain_sink.rs`, `render_world.rs`, `mesh_queue.rs`, `lod_draw.rs`, `lod_client.rs`, `mc-core/src/lod_ingest.rs`,
`mc-lod/src/mesh.rs`, `render-vk/src/lod/{cull,mod}.rs`, the LOD shaders, `biome_blend.rs`, `mc-settings/src/registry.rs`, the new script.
Decision notes to `docs/decisions/pending/gp1-r1-lod-ring.md`. `preland.py --quick --local`.

### 4.2 GP-2 BE-1 - chests drawn by a native emit, exact (M, builder, Vulkan; GL keeps the GL path)
**Setting.** `be_fast_path` (Performance > Vulkan Optimisations, Live), env `MC_BE_FAST=0|1` for A/B. Byte-identical with a CPU win, so the
proposed default is **on** (`identical-perf-default-on`); the user confirms.
**What, in order.**
1. **Bench + stress scene first** (`be_grid`, a Rust scene like `chest_grid`): a 24 x 24 field of chests and trapped chests in all four facings:
   singles, doubles along x and along z, L-shapes, three in a row, diagonal neighbours, trapped next to normal (never paired), a pair next to a
   single of the other kind, ender chests, signs, skulls; cameras at 100 / 300 / 600 drawn chests. Record `w_blockent` and `#be_drawn` before
   any change (per-chest cost, PC, flight record).
2. **Split** `render_chest` / `render_ender_chest` (`crates/client/src/block_entity_render.rs`) into `chest_visual(...) -> Option<ChestVisual>`
   (every input the renderer reads today, rule 1 of GP-2; `None` = the `north || west` half that draws nothing) and `emit_chest_gl(visual, d)`
   (today's GL calls, unchanged). GLTRACE identical (existing tests).
3. **Native emit** `emit_chest_native(visual, d)`: the base matrix by the same `mstack` operations in the same order (push, translate, scale,
   translate, the facing rotate and the double-chest shifts, translate), the lid angle by `lid_angle`, then the three parts' instances into N1's
   batch (`render-vk/src/entities/`, `vk_entity_sink`), and the state the GL path leaves (bound texture, `GL_RESCALE_NORMAL` off, colour, the
   lightmap coordinates `set_light` set). Batching and order stay N1's (a batch ends at the first part under another state).
4. **Proof** `MC_BE_FAST_CHECK=1`: each chest is emitted both ways into the emulator's command stream and the bytes (instances, state, epoch
   effects) are compared; a difference panics with the chest's visual. `MC_GFX_DIFF=be_fast` (as `entity_skip_diff.py`): 200 random cameras on
   `be_grid`, `chest_grid`, `chest_open`, `occl_chests`: 0 differing frames. Screens `chest_grid` / `chest_open` stay 0.000 % against the original.
5. **Ghost stress test** (client tests next to `net_client::block_entity_tests`, a server game over 127.0.0.1): 500 random steps on a 9 x 9 grid
   with random facings - place, break, replace (chest -> trapped, chest -> glass, chest -> ender chest), packets 52 / 53, a full chunk packet over
   the column, chunk unload / reload, open / close (event 54); after every step and frame: the drawn set (position, model, texture, facing, lid
   angle) of the native path == the GL path's == the set derived from the entities' state; no entry of any cache outlives its entity.
6. **Optional cache** (only if step 1 shows `chest_visual` itself matters): the visual memoized per (position, entity generation), dropped by
   `chest_mark_removed`, chunk unload and full chunk packets, checked against a fresh `chest_visual` in the check mode.
**Measure.** `w_blockent` at 100 / 300 / 600 drawn chests, before / after, interleaved A/B on the PC (target: >= 3x cheaper per drawn chest).
**Not in BE-1:** signs, skulls (BE-2), resident GPU instances (BE-3), item frames (C4c). **Files:** `block_entity_render.rs`, `vk_entity_sink.rs`,
`entity_model.rs`, `render-vk/src/entities/{mod,mstack,batch}.rs`, the new scene, `mc-settings/src/registry.rs`, a decision note
`docs/decisions/pending/gp2-be1-native-chests.md`. `preland.py --quick --local`.

## 5. Decisions for the user
**Answered 2026-11-06:** D1 = the clock-locked RTX proxy for now (no iGPU machine); D2 = `lod_ring` off until the user
accepts the seam shots, then decide its default and Auto N; D3 = yes, build the visually lossless items, each a switch
default off, decided from frame-compares and screenshots; D4 = no per-player simulation distance.
User later the same day: "Some optimizations don't need to be truly lossless, it just needs to preserve the original
look of the game as much as possible." So a visually lossless item whose screenshots show no visible change may be
proposed default ON (the user confirms); game behaviour stays identical.

- **D1** A machine with a weak iGPU for the gates (a laptop, a friend's PC), or the clock-locked RTX proxy (GPU-bound, but not UMA bandwidth).
- **D2** Defaults: `lod_ring` off (as `lod`), `be_fast_path` on (byte-identical), Auto N off until the seam shots are accepted.
- **D3** The "visually lossless" tier (BE-3 resident block-entity instances, E-2 entity pose on the GPU): sub-pixel vertex differences, no
  behaviour change; each a switch, default off, decided from frame-compares and screenshots.
- **D4** A per-player simulation distance (the server ticks fewer chunks for a player who asks): changes gameplay; not proposed unless wanted.

## 6. Decisions made in this plan (change freely)
- In ring mode the client keeps every chunk the server sends; only terrain meshes are replaced, so entities, block entities and client physics
  stay as they are. The ring's N never lowers what the server loads or ticks.
- The seam work makes L0 use the real mesher's own numbers (corner light, detail blocks) rather than a look-alike; exactness is tested per face.
- Ghost safety comes from "the list decides what is drawn, the cache never does", not from sweeps.
- Byte-identical items default on; items that are only visually lossless are off and the user's call.
