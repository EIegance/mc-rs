# CLIENT-PLAN-3 - client performance, third wave: streaming stutter first (plan, 2026-11-10)

Pre-planned from code reading only (no runs: the VM is full). Every gain below is an **estimate** until the slice's own measurement; every item names
the column it must move. Rules as CLIENT-PLAN-2: Vulkan is the default (GL stays vanilla, no new GL work); same picture -> default on, no setting (if a
switch exists it lives in Performance > Advanced); look-preserving -> clean side-by-side screenshots first; behaviour identical; weak iGPUs are the
target (gate GPU work on GPU ms: `gpu_gate.py`, the flight recorder's `g_*` columns); land only measured wins (`dont-land-what-isnt-good`).

**Not repeated here** (planned in CLIENT-PLAN-2, some in flight on agent branches, not on main at `baef1907d`): P-0 (rt_* columns), EMU-WET, MAP-TEX,
ENT-BAKE, MSTACK-SIMD, SPIN-UMA, E-2, STATIC-REPLAY, THREAD-BUDGET, RT-PRESENT, GP-6, RT-SPLIT, PAR-RECORD, GP-5, C12+, BE-3. Shipped before:
PERF-STREAM / -2 (mesh_defer, fill budget, async distance sort), STREAM-HITCH (inline cap, chunk_apply_cap 64, blank_slot, thread priority), C7 toroidal
window, SOD-*, CULL-FARM (`be_cheap_culling` kept verdicts), HZ-4 (memory pipe sends chunks uncompressed). Dependencies on those are named per item.

## 1. Why another streaming round (facts from the code and the last reports)
- **The benches never flew into new terrain.** `load_hitch_bench.py` flies 300 ticks centred on the spawn of a world pregenerated +-240 blocks
  (`--off` defaults to centred), and `perf-stream.md` / `streaming-hitch-2026-11-06.md` measured that. The user's dip ("800 -> 60 fps while chunks stream
  in") happens running into **new** terrain in single-player: the integrated server's terrain pool (`mc-core/src/perf/terrain.rs:35`, `cfg.workers` =
  half the logical CPUs up to 8, normal priority), its region IO pools (`perf/region_io.rs:46-50`) and LOD services generate and save while the client's
  8 mesh workers, decoder, LOD mesher and render thread run. The hitch report's cause 1 (render thread woken 20-50 ms late when every core is busy)
  appeared there only with 24 artificial spinners - fresh terrain is the real-world version of that load. A sustained 60 fps (the counter averages a
  second) also means ~16 ms frames for a whole second: per-section and per-light-cell costs on the main thread, not one hitch.
- **Per-arrival and per-section work on the frame thread** that scales with the streaming rate (all cited below): light notices (`ticks` 2-4 ms on
  chunk-arrival frames, `perf-stream.md` line 39/87), two 4096-cell scans per integrated section, a whole-`held` scan every frame, column snapshots
  re-copied after every mark. Each is small per unit and large at 2-5 k sections/s (RD 32 fill: 21 600 sections in 10 s, `perf-stream.md` line 78).
- **Per-section work on the render thread and GPU**: every uploaded vertex byte is copied into staging on the render thread (up to 64 MB a frame),
  region arenas grow in x1.5 steps with whole-arena GPU copies, and a full-pipeline barrier opens every frame that uploads.
- **Hidden farm**: CULL-FARM made chests, signs and mobs cost ~0 when hidden (skulls drawn dry); still always drawn: spawners (3.3 us each, gp2-be1),
  enchanting tables, beacons, end portals, minecarts with content, boats, TNT, arrows, falling blocks, players' bodies (`cull-farm.md` round 2 "NOT done").

## 2. Measure first: P-1 STREAM-REAL (S, first slice, builder)
1. `load_hitch_bench.py run --off 400 --speed 1.5` (and `--speed 2.5`, elytra-like) on a **fresh seed** in SP so the integrated server generates the
   path (new flag `--fresh SEED`: no pregenerated copy), RD 12 / 16 / 32, 4 interleaved rounds A/B. Plus the same with the process pinned to 4 logical
   CPUs (new `--cpus 4`: `SetProcessAffinityMask` at start, the weak-laptop stand-in) and a remote-server run with `chunk_send_rate` 12.
2. New frame-log spans / counts (always with `MC_FRAME_LOG`, flight columns where marked F): `release_held` + `#held` `#settle` `#parked` (F),
   `integ_scan` (F), `#light_cells` / `#mark_boxes` (positions seen vs distinct boxes in `collect_dirty`), `#snap_copied_kb`, `rt_stage_us` +
   `#rt_stage_kb` (F, needs P-0's rt plumbing), `#arena_grows` / `#arena_copy_kb`, `#gp_xfer` (GPU timestamp pair round the transfer block).
3. Report: frames > 16.7 / > 25 ms and p99 per run, the per-span shares on frames > 4 ms, worker-pool thread counts busy (perf counters of the pools).
   This ranks items 2-8 by measured share; an item whose column is < 0.1 ms on every run is dropped. Runs are GPU runs on the PC (client), one at a
   time; nothing CPU-heavy beside them.

## 3. Ranked items
Gain = frame-thread (main) / render-thread (rt) / GPU ms on streaming frames unless stated; est. = estimate. Tier: **T0** byte-identical (check mode +
`MC_GFX_DIFF` random cameras 0 differing frames + screens gate); **T1** same picture, other timing of *when* a mesh appears (already the perf layer's
class); **T2** look-preserving (screenshots, user decides).

| # | item | where | expected gain | size | tier |
|---|---|---|---|---|---|
| 1 | **P-1 STREAM-REAL** fresh-terrain bench, 4-CPU run, new spans | bench + frame log | ranks 2-8 | S | n/a |
| 2 | **NOTIFY-DEDUP** one mark per distinct section box in `collect_dirty`, column answers memoised | main, chunk-arrival frames | `ticks`/`remesh` 2-4 ms -> < 0.5 ms (est.) | S | T0 |
| 3 | **INTEG-SCAN** the two 4096-cell scans per integrated section become one table pass over the raw arrays | main, every fill frame | ~30-50 us a section -> ~3 us; 1-3 ms on burst frames (est.) | S | T0 |
| 4 | **HELD-INDEX** `release_held` visits only sections that can go (distance rings + deadline heap) | main, every frame of a fill | 0.5-2 ms a frame at RD 24-32 for the whole fill (est., unmeasured: no span today) | S-M | T0 |
| 5 | **STAGE-DIRECT** vertex/palette bytes written by the mesh worker into a mapped upload ring; rt only records copies | rt, fill frames | 0.5-5 ms rt on fill frames (est.); main stops waiting for it at the swap | M | T0 |
| 6 | **AUDIT-SAMPLE** RENDER-AUDIT's per-id listed check and graph audit on a rotating sample | rt + main, every frame | rt -10..15 % at RD 32 (PERF-GEN-3 note), graph audit 0.5-1 ms every 3rd frame | S | T0 picture (decision) |
| 7 | **SNAP-REV** mesh-ahead column snapshots reused while `Chunk::rev` holds instead of dropped on every mark | main, fill frames | `ahead_start`/`defer_rush` copies of ~160 KB a column mostly gone (est. 0.1-1 ms a fill frame) | S | T0 |
| 8 | **POOL-YIELD** (extends CLIENT-PLAN-2 THREAD-BUDGET to every machine in SP) the integrated server's worker pools below normal, total workers <= logical - 2 | stalls under generation | the 20-50 ms render-thread wake-ups of cause 1 (est.; P-1's fresh run decides) | S | T0 |
| 9 | **ARENA-PRESIZE** region arenas start at a learned size and grow x2 | GPU + rt on fill frames (iGPU) | most of ~8 grow copies a region; VRAM churn (est. 0.1-1 ms GPU per grow on iGPU) | S | T0 |
| 10 | **HIDE-REST** the remaining kinds (spawner, enchanting table, beacon base, end portal, piston, content minecarts, boats, TNT, arrows, falling blocks, player bodies; skulls Dry -> Skip) skipped or drawn dry when proven hidden | main + rt, farms | per hidden object 1-3 us main + its rt share (est.) | M | T0 |
| 11 | **UPLOAD-BARRIER** the per-frame transfer barrier waits only for earlier transfers, not earlier frames' vertex/fragment work | GPU, fill frames | one pipeline drain per uploading frame (est. 0.02-0.3 ms GPU, more on iGPU) | S | T0 (sync validation) |
| 12 | **FILL-SMOOTH** "Chunk Fill: Smooth": fill budget share 1/3, max 3 ms (decision) | main at 60-144 fps | fill frames 6 -> 3 ms of meshing at 60 fps; fill slower | S | T1 |
| 13 | **RT-AHEAD** one more frame queued to the render thread while a fill runs, only if P-1 shows main waiting at the swap on rt work | main/rt overlap | hides rt spikes up to one frame (est.) | M | T0 picture, +1 frame latency (decision) |

Ranking reason: 2-4 and 7 are frame-thread work that grows with the streaming rate, all T0 and small; they also shorten fills, because the fill budget
(`fill_budget`, game.rs:94-198) is spent partly on this bookkeeping. 5 and 9 move per-byte work off the render thread / GPU on exactly the frames that
dip. 6 is a steady-state win but needs the user's word on the self-checks. 8 targets the scenario no bench measured. 10 is the farm. 11-13 are
small, conditional or decisions.

## 4. Items

### 2. NOTIFY-DEDUP (S)
- **Where.** `Game::collect_dirty` (game.rs:2187-2209) calls `MeshQueue::notify_position_as` (mesh_queue.rs:1130) once per entry of `world.dirty` and
  `world.light_dirty`. `light_dirty` gets one entry per light cell that changed (`World` set-light path, mc-core/src/world.rs:2354), 64 per new section
  (2347-2352) and one per y of a height-map change (2890-2895): a column's arrival and its border / random light checks push hundreds to thousands.
- **Cost.** Per entry: `with_skip` (mesh_queue.rs:1203-1218) asks `loaded` for 9 columns, each `render_world::column_air_mask` (render_world.rs:234-243:
  a chunk-map lookup + a loop over every section of the column); then `mark_box` of the +-1 box (1-8 sections) and per section `add` (mesh_queue.rs:727-819):
  a `touched` push, the `skip` / `air` list scans, `col_index` / `held` / `state` / `settle` hash lookups, a clock read (`now()`, 900-906), `is_visible`.
  Est. 3-8 us per entry; `perf-stream.md` measured `ticks` 2-4 ms on chunk-arrival frames "client tick + remesh light notices".
- **Change.** (a) Memoise `loaded(x, z)` per column for the call (the world does not change inside `collect_dirty`). (b) Skip an entry whose (section
  box, cause) equals one already processed in this call (a small set keyed by box + cause; light cells come in runs inside one section). (c) Read the
  clock once per call and pass it to `add` (marks of one call share an instant). (d) The LOD notices (`block_changed` / `light_changed`) once per column
  per call if they are idempotent per column (check `lod_client`).
- **Why exact.** A second identical notice in the same call only re-runs `add` on sections already dirty / held / settling: `merged` stats and a `settle.last`
  renewal to the same instant; `touched` loses duplicates (its consumer `MeshAhead::forget` is idempotent). Check mode (`MC_NOTIFY_CHECK=1`): run both
  paths on a clone of the queue and compare dirty list (order, seq, cause), held, settle (seq, first, last, cause, ring), parked and the `touched` set.
- **Measure.** P-1 `#light_cells` vs `#mark_boxes`, spans `collect_dirty`, `remesh`, flight `ticks` p99 on chunk-arrival frames; unit test on a
  recorded dirty log of a fresh-terrain flight.

### 3. INTEG-SCAN (S)
- **Where.** `Game::integrate` (game.rs:2462-2495), for a live world (`remote.is_some()`, single-player included: the integrated server is a remote game):
  per section `World::render_section_bounds` (mc-core/src/world/entities.rs:2049-2069) then `create_block_entities` (game.rs:753-765). Each walks the
  4096 cells with `World::get_block` (world.rs:2158-2165: bounds checks, the chunk slot cache, `Section::get_block` with the `add` nibble) plus a `match`
  / `block::by_id(id).has_block_entity` per cell.
- **Cost.** ~8 200 `get_block` calls a section, est. 30-50 us; a fill integrates 2-5 k sections/s at RD 24-32 -> 3-10 % of the frame thread during the
  fill and 1-3 ms on burst frames; it is also time taken from the fill budget.
- **Change.** One pass over `Section::blocks` (+ `add`) with a static 4096-entry class table (bit 0: has a block entity; bit 1: id 85 / 113 / 44 / 126 or a
  stair), skipped at once when `non_air_block_count() == 0`; the raw index `y << 8 | z << 4 | x` ascending IS the scans' (y, z, x) order, so for the
  marked cells call `update_shape_at` / `stair_parts` and then `get_block_entity` exactly as today, in the same order (shapes first for the section,
  BEs after the whole group, as now). Optional: the mesh worker returns the candidate cell list with the mesh (it reads every cell already).
  Also check whether `get_block_entity` on an existing BE goes through a chunk `get_mut` (block_entities.rs:26-35 -> `chunk_at`), which bumps
  `Chunk::rev` (chunk.rs:470-474) and so forces the full `column_equal` compare (mesh_ahead.rs:232-243, ~30 KB per column x 9) for every later take
  around that column; if so, probe `block_entities.contains_key` read-only first and take the creating path only when it is missing.
- **Why exact.** The same calls with the same arguments in the same order; the table is derived from `block::by_id` at start (test: table == by_id for all
  4096 ids). Check mode runs the old scans on a clone and compares `block_bounds` and the BE maps.
- **Measure.** `integ_scan` span + `#integrated`; fill time to 90 % (`tp`) - expect equal or faster; rev fast-path ratio (`count_rev`).

### 4. HELD-INDEX (S-M)
- **Where.** `MeshQueue::release_held` (mesh_queue.rs:505-564), called every frame from `Game::release_held` (game.rs:2060 -> 2422) while any section is
  held. It iterates the whole `Gate::held` HashMap (367): per entry `squared_distance`, `Instant::duration_since`, `Limits::releases` (fill_gate.rs:51-60),
  `is_visible`, and a ring memo HashMap built per frame. `release_settled` (979-1030) does the same over `settle` every 5 ms.
- **Cost.** During a fill the gate holds the never-compiled sections beyond the release radius: at RD 32 up to tens of thousands (4 225 columns x up to 16).
  Est. 30-60 ns an entry -> 0.5-2 ms every frame for the 6-9 s of a fill. No span covers it today (it sits in the unspanned part of `updatechunks`; PERF-STREAM
  noted "~0.6 ms per big frame is not in any span").
- **Change.** Index held entries (a) by column Chebyshev ring round the camera chunk (re-bucket lazily when the camera chunk changes: the buckets keyed by
  column, the ring computed on visit), (b) a min-heap on `since + max_hold`, (c) a list of entries within 16 blocks. Each frame visits the heap's expired
  entries and the rings whose nearest possible distance passes `Limits::releases` for visible or hidden sections; `go` is sorted by `seq` as now. Same idea
  for `settle` (deadline heap on `first + most` and on `last + quiet`).
- **Why exact.** The set released per frame is the set the full scan releases (the predicates are monotone in distance and time; a check mode runs the full
  scan and asserts the same set), and the order is by `seq` in both. `camera_moving` keeps being called once a frame (it has state).
- **Measure.** New span `release_held` + `#held`; flight `updatechunks` p50 during a fill at RD 24 / 32; mesh order log equality on a replay.

### 5. STAGE-DIRECT (M; step 1 S)
- **Where.** `Inner::record_transfers_of` (render-vk/src/terrain/renderer.rs:2115 on) on the render thread: for each pending section it copies
  `p.vertex_bytes()` into the mapped staging buffer (2177-2188) and writes the palette words one `u32` at a time (2189-2196). `UPLOAD_BUDGET` = 64 MB
  a frame (renderer.rs:65). Vertices are 16 B (palette form) or 28 B (vertex.rs:44-46), 4 per quad.
- **Cost.** A surface section of 2-4 k quads is 130-450 KB; a fill frame uploading 20-80 sections writes 3-30 MB into write-combined memory on the render
  thread (est. 0.5-5 ms) - the thread CLIENT-PLAN-2 found to be the limiter, and the one the frame thread waits for at the swap.
- **Change.** Step 1 (S): the palette words as one slice copy (little-endian host; `bytemuck::cast_slice`). Step 2 (M): the mesh-ahead pool closure
  (client mesh_ahead.rs:362-373, where `preparer.prepare` makes the `CompactLayer`) writes vertex + palette bytes into a persistently mapped upload ring
  (host-visible, tagged by the frame that consumes it, freed by fence like the arenas' `free_after`); the `CompactLayer` carries `(ring offset, len)`;
  `record_transfers_of` only records `vkCmdCopyBuffer` regions. Inline meshes and refused jobs keep today's path / release their ring range. On UMA
  devices this ring is GP-6's "arena written in place" (do them as one design; GP-6 skips the copy too).
- **Why exact.** The same bytes reach the same arena ranges in the same frame. Check mode: compare the ring range with `vertex_bytes()` before recording.
- **Measure.** `rt_stage_us`, `#rt_stage_kb` (P-0 rt plumbing), `rt_terrain`; flight `#swap_us` / `#emu_wait_us` on fill frames; P-1 RD 32 runs.

### 6. AUDIT-SAMPLE (S, user decision D1)
- **Where.** `Terrain::draw_pass_ids_in_frame` (renderer.rs:809-841) judges every listed id of every non-depth pass (`audit::judge_handle`, audit.rs:198-213:
  book + key + layer-mask reads) and locks the audit mutex once a pass (`audit_listed`, 1984-2001); `RenderWorld::audit_graph` (render_world.rs:2040)
  runs ray segments every third frame under `chunk_audit` Light.
- **Cost.** QUEUE PERF-GEN: "RENDER-AUDIT per-pass id check 15 % render thread RD32" (PERF-GEN-3 sampling); PERF-STREAM: `graph` 0.5-1 ms with the
  walk audit every 3rd frame.
- **Change.** Light mode audits a rotating 1/16 of the listed ids per pass (every id within 16 frames: detection of a lost section moves from 1 frame to
  <= 16) and the graph audit every 16th frame; Full keeps every id / every 3rd frame; Off as now. This is ROADMAP C9's "rotating self-check sample".
- **Why same picture.** The audits only read and report; the picture and behaviour do not depend on them (a caught walk disables the graph for seconds -
  a detection delay, not a picture change, unless a real fault exists).
- **Measure.** P-0 `rt_terrain` / rt ms at RD 24 / 32 spin (`gpu_gate.py` spin window, the rt columns) and `graph` span.

### 7. SNAP-REV (S)
- **Where.** `ColumnCache::column` (mesh_ahead.rs:118-135) snapshots a whole column (`snapshot`, 154-174: every section cloned, ~10 KB + 5 heap blocks
  each, ~160 KB / ~90 allocations a column) on the frame thread inside `ahead_start` (`predict`) and `defer_rush`. `MeshAhead::forget` (466-475) drops the
  column's snapshot for every touched key (game.rs:2627-2630), i.e. after every neighbour-arrival and light re-mark - which during a fill is most columns
  near the camera, again and again.
- **Change.** Keep the entry on `forget` (still discard the in-flight job) and reuse it in `column()` only while the live chunk's `rev` equals the
  snapshot's (`t.rev`, the HZ-1 contract: equal revision = same blocks, metadata, light, height map, biomes). Second step if P-1 shows copies still large:
  per-section `Arc` copies keyed by `(cx, sy, cz)` + the column rev, so a 3-section job copies 27 sections at most, not 9 columns.
- **Why exact.** `MeshInput::matches` (215-253) still decides whether a worker mesh is used; a stale copy only costs a refused mesh.
- **Measure.** `cache_stats` (copied / reused, 556), `#snap_copied_kb`, spans `ahead_start`, `defer_rush`, `refused` count unchanged or lower.

### 8. POOL-YIELD (S; extends CLIENT-PLAN-2 #8 THREAD-BUDGET)
- **Where.** Threads at normal priority beside the frame / render threads (`main_priority.rs`: those two one step above normal, mesh-ahead below normal,
  "the other threads keep the normal priority"): terrain (`perf/terrain.rs:35`), region read / zlib (`perf/region_io.rs:46-50`), far ring
  (`mc-server/src/far_ring.rs:491`), LOD send / live / import, the client's LOD plan / mesh pools (`lod_render.rs:160-161`), the chunk decoder.
- **Change.** In-process (integrated server) runs: those pools below normal; total pool threads capped at `logical - 2` (the frame and render threads keep
  a core each), split by a fixed table (terrain first while a fill runs). CLIENT-PLAN-2's THREAD-BUDGET (laptops <= 8 logical) becomes the small-machine
  row of the same table. The dedicated server keeps its settings.
- **Why exact.** Thread counts and priorities never change results (each pool's results are committed in the game's order; `PerfConfig` doc).
- **Measure.** P-1 fresh-terrain runs on the PC and with `--cpus 4`: frames > 16.7 / > 25 ms, `#emu_pickup_us`, fill time (must not get slower than
  +5 %), server tick time (`MCRS|Chunks` rate) unchanged.

### 9. ARENA-PRESIZE (S, decision D3 for iGPU memory)
- **Where.** `book::INITIAL_ARENA_VERTICES` = 64 Ki (book.rs:33), `grown_capacity` x1.5 (167-170), `Inner::ensure_phys` (renderer.rs:1842-1870): every growth
  makes a new GpuOnly buffer and copies the whole old arena; the old one is retired after the frames in flight. A region is 8 x 8 columns x 16 sections.
- **Cost.** A region ending at ~1.5 M vertices of layer 0 (est. for an 8x8 surface region) grows ~8 times, copying ~2x its final size in total, with a
  `vkCreateBuffer` + allocation each time; a fill creates and grows dozens of regions in the same seconds. On an iGPU the copies use the shared memory
  bandwidth of exactly the frames that dip.
- **Change.** A new region's arena starts at a hint: the capacity the same region key had when it was dropped this session (a small map), else the median
  final capacity of the live regions of that layer; the first two growths x2. A region's arena is never shrunk while it lives (as now).
- **Why exact.** Only offsets change; the table entries carry them; same vertices, same draws (T0 via `MC_GFX_DIFF`).
- **Measure.** `#arena_grows`, `#arena_copy_kb`, `#gp_xfer`; VRAM (`MC_MEMSTAT`) at RD 16 / 32 after a fill (no more than +15 %).

### 10. HIDE-REST (M)
- **Where.** The entity pass' verdict (game.rs:4380-4416): `Skip`, `Dry` (renderer runs without model parts: `entity_model::with_dry`) or drawn; kinds
  without `occlusion::entity_bounds` are always drawn (counted in `ent_other`). Block entities: `occlusion::block_entity_eligible` (occlusion.rs:1662)
  admits chests, ender chests, signs and skulls (`block_entity_skip_safe`, 1656: Skip only for the first three, skulls go Dry); enchanting tables, spawners
  (spinning display mob, block_entity_render.rs:1344), beacons, end portals and moving pistons are always drawn.
- **Change.** Give those kinds bounds (spawner: block box grown by the display mob's scaled box; enchanting table: +0.75 up for the book; beacon: the base
  block only, the beam is not hidden; end portal, piston: the block box; skulls: Skip once audited; minecarts with content, boats, TNT, arrows, falling blocks: their entity boxes;
  players: the body) and route a proven-hidden one to `Dry` first (exact by the occlusion audit: the dry draw leaves the GL state the real one leaves;
  `occlusion_audit.rs`), to `Skip` only where the audit shows no leftovers. Keep every renderer side effect: beacon's `getBeamAngle` step runs each frame
  (block_entity_render.rs:1193), a player's name tag (seen through walls) is still drawn.
- **Why exact.** Hidden = no pixel (the proofs of CULL-FARM); state leftovers equal (audit per kind, `entity_skip_diff.py` 0 differing frames).
- **Measure.** `cull_farm_pc.py` with a variant scene (`tools/screens/build_world.py`): 4 spawners, 10 hopper / chest minecarts, 1 player behind the wall;
  `ent_other`, `be_cand`, `entities`, `w_blockent`, rt ms.

### 11. UPLOAD-BARRIER (S, risk medium)
- **Where.** renderer.rs:2142-2154: the first barrier of every frame with uploads waits on `TRANSFER | VERTEX_INPUT | VERTEX_SHADER | FRAGMENT_SHADER`
  of everything earlier on the queue (the previous frames) before this frame's transfers - and the frame's passes wait for the transfers.
- **Change.** Source stage `TRANSFER` only (the order against earlier copies and growth copies stays). Before landing, prove the write-after-read case is
  covered elsewhere: ranges come back only through `release_upto(tag)` after the frames that drew them completed (alloc.rs `free_after` / `release_upto`,
  the retire tags), and each frame slot's staging is reused only after its fence. If any case is not covered, drop the item.
- **Why exact.** No hazard by that rule; the Khronos validation layer with synchronization validation must report nothing on the P-1 run, and
  `MC_GFX_DIFF` 0 differing frames.
- **Measure.** `#gpu_us` and `#gp_xfer` on fill frames, `gpu_gate.py --proxy 4k` with a fly window (new `--fly` mode: the spin bench does not upload).

### 12. FILL-SMOOTH (S, decision D4)
`fill_budget` (game.rs:94-198): a fill may use 2/3 of the frame without its meshing, 0.5-6 ms. At 60-144 fps that is 3-6 ms of every fill frame. Offer
"Chunk Fill: Smooth" next to the existing "Fastest" (share 1/3, max 3 ms): the picture of a settled frame is the same, terrain appears later (T1).
Measure: P-1 at a 60 / 144 fps cap: frame p99 and fill time to 90 %.

### 13. RT-AHEAD (M, only on P-1 evidence, decision D5)
If P-1 shows the frame thread waiting at the swap (`#swap_us`, `#emu_pickup_us`) on frames where the render thread is busy (not descheduled), let the
frame thread queue one more frame while a fill runs (two frames of commands in flight in the emulator queue). Same picture, one frame more input latency
during fills only (1.25 ms at 800 fps, 7 ms at 144). Measure: frames > 16.7 ms and p99 on fill runs; latency stated in the decision note.

## 5. Proving "same picture" (as CLIENT-PLAN-2 section 6)
T0 items: a check mode that runs old and new on the same input and panics on a difference (named per item above), `MC_GFX_DIFF=<key>` random cameras on
the SOD-18 scene list + `cull_farm` + a fresh-terrain fly scene (new: frames mid-fill are where 5, 9, 11 could differ), 0 differing frames, and the screens
gate at the next `land.py --full`. Items 2, 3, 4, 7 change no frame bytes by construction: their gate is the queue / world state equality plus the mesh
order log (`mesh_order_log`) of a replayed fill being identical. Behaviour: none touches ticks, packets or Random; 3 keeps the same world calls in the
same order (BE creation order = draw order of block entities).

## 6. Slices in order (max 2 working agents, client lane)
1. **P-1** (builder, S) - the fresh-terrain bench and the spans; first report ranks the rest.
2. **NOTIFY-DEDUP + INTEG-SCAN** (one builder, S+S: game.rs `collect_dirty` / `integrate`) in parallel with **HELD-INDEX** (mesh_queue.rs).
3. **SNAP-REV** (S) + **STAGE-DIRECT step 1** (S); then **STAGE-DIRECT step 2** with GP-6 as one design (M, after P-0 lands for the rt columns).
4. **POOL-YIELD** (S) if P-1's fresh run shows the wake-up stalls; **ARENA-PRESIZE** (S).
5. **AUDIT-SAMPLE** after D1; **HIDE-REST** (M) after EMU-WET lands (both touch the entity pass and the dry sink).
6. **UPLOAD-BARRIER**, **FILL-SMOOTH**, **RT-AHEAD** as the records and decisions say.

## 7. Decisions for the user (recommendation first)
- **D1 AUDIT-SAMPLE:** the terrain self-checks (RENDER-AUDIT) check a rotating sample instead of every section every frame; a lost section is caught within
  ~16 frames instead of 1. Recommended: yes (it is ROADMAP C9, still open). Alternative: keep full checks and their cost.
- **D2 POOL-YIELD in single-player:** the integrated server's generation / save threads run below normal priority and share at most all-but-two cores
  with the client's workers; chunk generation may finish a little later on a busy machine. Recommended: yes, if P-1 shows the stalls.
- **D3 ARENA-PRESIZE memory:** up to ~15 % more video memory held by the terrain on integrated GPUs (shared RAM) in exchange for fewer copies. Recommended:
  yes with the cap; no if the iGPU has < 2 GB shared.
- **D4 FILL-SMOOTH:** a "Smooth" chunk-fill option (terrain appears slower, fill frames lighter at 60-144 fps). Recommended: offer it, default the current
  "Balanced" behaviour; the user picks after the P-1 numbers.
- **D5 RT-AHEAD:** one frame more input latency during fills in exchange for fewer spikes. Recommended: wait for P-1; build only if the swap waits are
  render-thread work, not OS scheduling.

## 8. Outside sources (ideas only, no code)
| source | idea | here |
|---|---|---|
| Sodium (CaffeineMC; PolyForm Shield since 0.6) | upload staging written by the meshing threads, region arenas | STAGE-DIRECT, ARENA-PRESIZE |
| Vulkan guide / Khronos samples (Apache-2.0) | persistently mapped upload rings, minimal barriers, synchronization validation | STAGE-DIRECT, UPLOAD-BARRIER |
| Lithium (LGPL-3.0) | indexed "only visit what can change" sets instead of scans | HELD-INDEX, NOTIFY-DEDUP |
| ImmediatelyFast / Entity Culling (tr7zw, custom licence: ideas only) | culling block entities and non-mob entities behind walls | HIDE-REST |

## User decisions (2026-11-10)

- D1 AUDIT-SAMPLE: **yes, rotating sample**.
- D2 POOL-YIELD: **yes, if P-1 measures the stalls**.
- D4 FILL-SMOOTH: **offer "Smooth", default Balanced**; the user picks after the P-1 numbers.
- D3, D5: not asked; recommendations stand (D3 with the cap, D5 wait for P-1).

## Results of the first slice (agent cp3, 2026-11-11; full tables `U:/mcwt/reports/agent-cp3.md`)

P-1 ran on the PC (RTX 4060 Ti, fresh seed, flight 300 ticks at 1.5 b/tick, RD 12-32, also pinned to 4 logical CPUs and against a dedicated server).
- **Landed:** NOTIFY-DEDUP (collect_dirty + remesh 40-62 ms -> 20-32 ms a window, worst frame 1.3-1.7 -> 0.1 ms; 90 % of the light notices were repeats) and
  INTEG-SCAN (integ_scan 715-746 ms -> 106-127 ms a window, worst frame 2.1-2.4 -> 0.7 ms). Switch `MC_CP3_OFF=notify,integ` (diagnostic, no setting).
- **Dropped on the numbers:** SNAP-REV (copied KB -0.5 / -4 %: a column's revision moves with every light or neighbour write), ARENA-PRESIZE (copies -90 %, but
  +44-69 % arena memory against the D3 cap of +15 %, and the transfer block is 2-4 us of GPU a frame either way). STAGE-DIRECT is not worth building here
  (`rt_stage_us` <= 0.1 s per 15 s window, max 0.4 ms a frame).
- **Next by measured share:** POOL-YIELD (the pinned runs' frames over 14 ms have 1-2 ms of CPU: the main thread is not scheduled), then HELD-INDEX
  (`release_held` 0.61-0.67 s per window, 5 % of the main thread's CPU, now the largest streaming span).
