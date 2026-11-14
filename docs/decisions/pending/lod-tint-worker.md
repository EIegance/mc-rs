# LK-4 costs: tint clipmap on a worker, word-wise writes; stress metric split (agent ab7bca83, 2026-11-13)

Spec: the coordinator's brief after `lod-render-thread.md` (fix 0 and fix 4). Look is unchanged: the clipmap algorithm (`TintClip`) is the same code, only
who runs it and how its rows reach the buffer changed.

## Decisions
- **Worker thread** (`lod_tint.rs` `TintWorker` / `TintShared`, thread `lod-tint`): moves, surface maps, real-chunk biomes, colour table, radius and
  `process` all run there. The game thread queues commands (`TintShared::surface/camera/feed/table/reset`) and takes ready rows (`take_batch`) to send on in
  the emulator stream. Budget: `WORK_PER_TICK` per 50 ms as before (25 ms cycles, 12 k-sample slices: the lock is held about 50 us at a time).
  The game thread never waits: `feed_state` uses `try_lock` (no answer = ask again next tick).
- The real chunks' biomes are still read on the game thread (`chunk_biomes` needs the world), but only copied into the queue; `feed_chunk` runs on the worker.
  A feed carries the window origin it was read for; `fed()` only clears the want flag when the window did not move since.
- Rows reach the renderer up to one cycle (25 ms) later than before. Nothing waits for them; the final texel values are the same (test
  `the_worker_makes_the_rows_the_direct_calls_make` compares the written buffer with the direct path).
- `set_surface` no longer clones the surface map for the equality check.
- **Render thread**: `set_tint_clip` writes the rows as words straight into the mapping (`HostBuffer::write_words`, no byte `Vec` per row) and flushes once per
  call (non-coherent memory flushed the whole rest of the buffer once per row before).
- `reset()` (dimension change) drops queued commands and ready rows of the old world.

## Stress suite
- New columns: `rt_work` (busy tags minus fence, acquire, present), `rt_fence`, `rt_swap`, `lod_gpu` (`#gp_lod`), `lod_cpu` (`#rt_lod_us`, new counter round
  `draw_in_frame`, `rt_stats::lod_cpu`), plus printed p99s. The old `render` column (the `frame` tag) is kept as `rt_frame` in the JSON.
- New scenario `lodfly256` (LOD 256, RD 16, flight at 1 block a tick): the clipmap churn the static `lod256` look-around does not have.
- Baseline re-recorded for lod256, flyover32 and lodfly256 on origin/main + the instrumentation only (branch `tmpbase-ab7`, not landed); flyover32 alone on the GPU, lod256 with one other agent client on it (no quiet window came).

## Not done
- LG-3 style device-local arena for the clipmap (fix 1 of the render-thread note); unit tests of `lod_tint` ran only in the preland (feature `client/vulkan`).

## Numbers (RTX 4060 Ti, stress.py --compare, 3 interleaved rounds, A = LK-4 before 3dbf6fea, B = this fix; positive = B better)
| scenario | main ms | main p99 | rt work ms | rt work p99 | 1% low fps |
|---|---|---|---|---|---|
| lodfly256 | 0.41 (+8%) | 1.48 (+15%) | 0.32 (+1%) | 0.68 (+7%) | 397 (+67%) |
| lod256 | 0.38 (+7%) | 1.23 (+18%) | 0.35 (-2%) | 0.71 (+2%) | 434 (+53%) |
| flyover32 (no LOD, control) | 0.81 (+4%) | 1.94 (+11%) | 0.49 (+8%) | 1.06 (+14%) | 331 (+20%) |
Round 2 of this run shared the GPU with another agent's client (A side 400-480 fps): read the medians as direction, not size. The quiet first run of
lodfly256 gave 1% low 250/299/301 (A) against 380/408/424 (B). The per-tick clipmap CPU hides in the frame average (13 frames a tick); the p99 and the
1% low carry it. Baseline: forest16, mobs420, redstone, tnt in stress-baseline.json are still the old dbe0dc50f rows (old column set); lod256 was
re-recorded with another client on the GPU (710 fps against 830 alone).
