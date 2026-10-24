## D-pending: SOD-12 mesh-ahead scheduling (clone cache, adaptive depth, per-thread cache storage; the cost estimator did not pay)

**What.** Three changes to the performance layer's mesh-ahead (`mesh_ahead.rs`, `block_renderer.rs`); vanilla's picks, the upload order and every
`CompiledChunk` byte are untouched, all three default ON (identical picture, CPU win):

1. **Clone cache** (`ColumnCache`): the nine columns of a guess's `MeshInput` are `Arc` snapshots of the whole column, shared by the copies of the
   neighbouring sections (LRU, 256 columns, about 80 KB each). Before, each guess cloned 27 sections (about 380 KB, 135 allocations) on the main
   thread. A snapshot is dropped when a section of its column is marked dirty (`MeshAhead::forget`); `MeshInput::matches` still compares the copy
   with the world at `take`, so a stale snapshot costs a refused mesh, never a wrong one (`meshes_made_ahead_are_the_inline_meshes` edits the world
   announced and unannounced). The worker compiles through `render_world::compile_chunk_window` (the same `compile_view` as `compile_chunk_in`).
2. **Depth that follows the picks** (`MeshAhead::depth`): four jobs per worker at least, and 1.5 x the most sections a frame picked in the last 8
   frames (up to 16 per worker). With a fixed 4 per worker a frame that picks more sections than that meshes the rest inline on the main thread
   while the workers idle (40 picks a frame on 8 workers, 12 on 3).
3. **Per-thread cache storage** (`block_renderer::scratch`): the light / tint / fluid caches' arrays (64 + 7 + 2 x 37 + 23 KB) are kept per thread
   and reset, not allocated per compile. Also: a section with no block is not copied (a 4096-byte check).

A/B switches: `MC_SOD12_CACHE=0`, `MC_SOD12_DEPTH=0`, `MC_SOD12_SCRATCH=0`.

**Not kept: the cost estimator.** Built (`mesh_cost.rs`, test-only now): a linear model of the cell counts per class (air, solid, fluid, foliage,
other) and the cells beside air along x and y, fitted to 8 877 sections of the bench worlds: R2 0.95, mean relative error 12.5 % (the mean of each
dominant class: R2 0.20, 58 %). Used as the scheduler (skip empties, bound the compile work in flight to a budget per worker) it gave nothing: the
guesses were 94 % used already, the workers have idle time, and the pass over 4096 ids costs the main thread 3-6 us a candidate (+7-9 % of the
remaining mesh-ahead cost). The picks cannot depend on it (FIFO = pick order), so it could only drop or delay a guess. Re-run: `cost_model_fit`.

**Why not rely on dirty marks instead of comparing at `take`** (about a third of the remaining main-thread cost): a world change that is not marked
would then put a stale mesh on screen; the compare is the proof the mesh equals the inline one.

**Evidence** (`docs/research/SODIUM_PLAN.md` 5.3). Sim of the main thread's cost per picked section: -41 % (6 picks a frame), -81 % (40 picks on 8
workers), -65 % (12 picks on 3), -43 % (ocean). Real client at a 120 fps cap (clean rounds only: another agent's game on the GPU makes a round 10 x slower
in the terrain pass), mesh time per compiled section -10 % (load) and -14 % (flight), mesh-ahead spans -34 % / -29 %, 1 % low 64 -> 66 fps (near the
noise). Proofs: `meshes_made_ahead_are_the_inline_meshes` (also: the picks with and without workers are identical over 260 frames; a real run's
`MC_MESH_ORDER_LOG` differs between two runs of the same exe at pick 15, so it cannot be diffed), `scratch_meshes_are_identical` (45 000 sections),
screens 42/42 at 0.000 % with the layer.

**Open.** `take`'s comparison of 27 sections with the world is now the largest part of the main-thread cost left (0.009 of 0.023 ms a section); a
cheaper exact proof would need a change counter on sections. The client relight's per-copy light window is still cloned for each guess.
