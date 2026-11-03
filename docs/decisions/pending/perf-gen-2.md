# D-pending: PERF-GEN-2 - the opaque pass's visibility lookups and the cull's column scan

User 2026-11-03: general client perf, after PERF-GEN-1 (`perf-gen-1.md`). Same scope (standing / looking round in loaded terrain), same tool
(`tools/scripts/gen_bench.py`, RTX 4060 Ti, 1280x720, Vulkan, perf-layer client, `perf-probe` build; the bench runs with the frame log on).

**Profile before** (plains RD 32, main thread): `MeshQueue::is_visible` 26 % self (one `PosMap` lookup per section of the pass loop, a cache miss
each; line 543 alone 25 %), `render_pass` loop 10 %, `cull_classified` 16 % inclusive (hash entry + a 16-row flag loop per column), of which the
column list for the cull (all chunk keys + a hash lookup per flagged column to find those whose chunk is gone) 5 %.

**Cuts** (identical flags, identical images; default on, no setting, no change to the streaming paths).
1. `VisTable` (`mesh_queue.rs`): a dense, direct-mapped mirror of the per-column flags of `MeshQueue::state` (per column: a `hidden` and a
   not-empty mask, tagged with the column; `size x size`, size = window width rounded up to a power of two, index = two masks). Every write of
   `state` stores its column again (`sync_col` / `VisTable::store`: cull, cull_classified, compiled, recycle_section, retire_air, clear_column;
   `prune_columns` releases). `is_visible` (both terrain passes, F3 counts, the sprite catch-up) reads the table; a column without an entry (or whose
   slot another column holds) is answered by the map, so the answer is always the map's (debug builds assert it on every call).
2. `cull_classified` skips a column without touching the map when, by the mirror, writing the whole-column class would change nothing: wholly
   Outside with no visible non-empty section left, or wholly Inside with no hidden non-empty section left (`class_of` is pure). The settled columns
   behind the camera and in the middle of the view are then a table read and a region-table class.
3. `cull_chunks` culls the loaded columns straight from the chunk map (`cull_classified_part`, `end_cull` advances `cullStep` once as before) and
   looks for flagged columns whose chunk is gone only when the map has more flagged columns than the world has chunks (`flagged_columns`).
Tests: `mesh_queue::tests::the_visible_mirror_and_the_skips_follow_the_map` (columns that share a table slot, compiled / recycled / pruned
sections, `cull` vs `cull_classified` vs a two-part cull over 300 frames, flags and `is_visible` equal throughout); the existing
`region_cull` flag tests. Look gate: Vulkan PNGs of plains, forest, sg_village, sg_mountain, sg_cave, ents_nether, anim_mix, anim_blocks7,
anim_hd64_away, base vs after: byte identical (`U:/mcwt/agent-a5abb105cf6dd5992-bench/img`).

**Before / after** (interleaved base / after per cell, one round; PC otherwise idle; main = `cpu_total`, rt = render-thread CPU incl. spins,
GPU = `MC_GPU_TIMER` frame):

| scene | RD | frame ms (fps) before | after | main CPU ms before / after | render thread CPU ms before / after | GPU ms before / after |
|---|---|---|---|---|---|---|
| plains | 12 | 0.360 (2779) | 0.338 (2962, -6 %) | 0.318 / 0.293 | 0.301 / 0.290 | 0.120 / 0.121 |
| plains | 16 | 0.440 (2270) | 0.404 (2476, -8 %) | 0.400 / 0.360 | 0.360 / 0.343 | 0.167 / 0.166 |
| plains | 32 | 1.338 (747) | 1.054 (949, -21 %) | 1.114 / 0.863 | 0.772 / 0.698 | 0.472 / 0.478 |
| forest | 12 | 0.336 (2978) | 0.326 (3068, -3 %) | 0.286 / 0.270 | 0.277 / 0.271 | 0.149 / 0.148 |
| forest | 16 | 0.449 (2226) | 0.399 (2504, -11 %) | 0.389 / 0.335 | 0.354 / 0.329 | 0.206 / 0.212 |
| forest | 32 | 1.095 (913) | 0.875 (1143, -20 %) | 1.043 / 0.797 | 0.709 / 0.682 | 0.502 / 0.533 |
| village | 12 | 0.358 (2793) | 0.329 (3038, -8 %) | 0.318 / 0.289 | 0.297 / 0.284 | 0.111 / 0.110 |
| village | 16 | 0.469 (2134) | 0.415 (2409, -12 %) | 0.418 / 0.367 | 0.373 / 0.346 | 0.162 / 0.161 |
| village | 32 | 1.326 (754) | 1.066 (938, -20 %) | 1.128 / 0.861 | 0.816 / 0.767 | 0.458 / 0.457 |
| mountain | 12 | 0.339 (2946) | 0.328 (3047, -3 %) | 0.297 / 0.278 | 0.272 / 0.267 | 0.140 / 0.140 |
| mountain | 16 | 0.451 (2215) | 0.404 (2473, -10 %) | 0.399 / 0.351 | 0.326 / 0.317 | 0.156 / 0.156 |
| mountain | 32 | 1.287 (777) | 1.016 (984, -21 %) | 1.070 / 0.821 | 0.784 / 0.739 | 0.357 / 0.339 |
| cave | 12 | 0.282 (3542) | 0.270 (3701, -4 %) | 0.249 / 0.231 | 0.230 / 0.221 | 0.052 / 0.052 |
| cave | 16 | 0.373 (2679) | 0.349 (2865, -6 %) | 0.342 / 0.308 | 0.266 / 0.264 | 0.052 / 0.052 |
| cave | 32 | 1.073 (932) | 0.819 (1221, -24 %) | 0.994 / 0.751 | 0.446 / 0.434 | 0.060 / 0.060 |

(The "frame ms" column is the mean wall per frame of the steady frames; the main-thread span `cull` at RD 32 goes 0.265 -> 0.166 ms and `terrain`
0.381 -> 0.294 ms in plains.) Profile after (plains RD 32): `render_pass` loop 17 % self, `VisTable::get` 13 %, `is_visible` 6 %: what is left
is the latency of the random walk (slot, table entry, graph flag) in distance order, about 40 000 lookups a frame in two passes.

**Tried and not shipped.** A software prefetch of the slot a few entries ahead in the pass loop: main CPU -2 % (0.845 / 0.837 vs 0.865 / 0.832 ms),
inside the noise, and it needs `unsafe`; dropped. Reusing the last frame's cull for an unmoved camera: the bench (and every turning camera) gets
nothing from it and a still camera is rare in play; not done.

**Next, if wanted.** (1) A slot-indexed visible bitmap (8 KB at RD 32, L1) kept by change events (a section's flag flips only at the frustum edge)
would remove the table read and the slot read of the hidden sections from the pass loop; needs events from the cull to the renderer's slot window
(aliasing of columns outside the window and slot recycling make it the delicate part). (2) `block_entity_render::Sig::of` walks every loaded chunk
every frame (2.9 % of main at RD 32): a world-level load / block-entity counter would make it free. (3) `terrain_frame_figures` locks the render
thread's terrain statistics (11 % of main in the profile) only with `MC_FRAME_LOG` on, i.e. in the bench; not in play.
