# CLIENT-PERF-6 A: cull memo + two-thread cull filter (2026-11-13, builder, no user decision: same picture, no setting)

- `cull_chunks` (`game.rs`) is skipped when it cannot change a flag: the frustum matrices, camera, loaded-column set (count + sum of a mix of the
  coordinates), span, `MeshQueue::state_rev` (bumped by every non-cull write of the section states) and the pending/region flags are bit-identical for 16
  culls in a row (one full round of the 1/16 stagger: every flag is then the verdict of the current frustum). `cullStep` still advances, so after any change
  the stagger runs as without the skip. Any input change restarts the count (stale flags of compiled-empty sections keep their vanilla 16-frame refresh).
  Proof: unit test `skipping_leaves_the_flags_of_running_every_cull` (random walk, a queue that skips vs one that culls every frame: same flags, same
  `cullStep` every frame). Kill switch: `MC_CP3_OFF=cullmemo`.
- Moving frames: `MeshQueue::cull_view().filter` (read only: which columns have nothing to do, the first test of `cull_classified_part`) runs on the two halves
  of the loaded columns, one on a persistent worker (`fork_join.rs`, sleeps between calls, no spinning), the rest (columns with work, a few percent) by the
  existing serial part. Same flags: test `a_filtered_cull_leaves_the_flags_of_the_whole_cull`. Only with >= 1500 loaded columns. Kill switch `MC_CP3_OFF=cullpar`.
- Not built: B (GPU-resident pass lists). Measured RD 32 spin, RTX 4060 Ti: main 0.61 ms, cull 0.171, terrain pass 0.142 + water 0.090 (`t_render` 0.228
  with `t_sink` 0.014, `t_wsort` 0.014, `tsort` 0.012: the per-entry loop + graph is ~0.15-0.19), `#terrain_drawn` 3299 of 6372 visible (3073 graph-culled
  ghosts already dropped by CLIENT-PERF-5). It needs a new compute stage (bit tests of two bitmaps, ring / fog tests in the shader), the render thread owning
  the resident list (pending-upload filter, translucent far-to-near order stays a CPU sort), so it is a slice of its own.
