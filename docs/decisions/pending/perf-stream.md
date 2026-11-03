# PERF-STREAM: frame dips while new terrain streams in (user 2026-11-03, top priority)

**Bench**: `tools/scripts/load_hitch_bench.py run` (fly 25 s at 20 blocks/s into ungenerated terrain, singleplayer, 1280x720 background window, unlimited fps,
defaults, Vulkan + perf layer; window = path ticks 500..999, the bench's own end-of-path re-window at tick 1000 left out) and `tp` (3 teleports of 1000+ blocks).
PC, before = main 35ed2c7df built through screens.py, after = this branch. Same world, same path, interleaved runs.

## What took the frame (before, flight, RD 12-32)
- `updatechunks` 2-6 ms frames holding 1-3 sections: picks with no finished worker mesh compiled **inline** on the frame thread (0.3-6 ms a full section).
- `mesh_upload` (renderer `replace`) 2-4 ms for one big section: `FaceMasks::scan` (occlusion) + `SectionVis::build` (section graph) on the frame thread.
- RD 24/32: `terrain` 7-14 ms every 4 blocks moved: `DistanceChunkSorter` re-sort of 67600 slots (merge sort, both distances per comparison) = 5.5 ms at RD 32.
- The fixed 1.5 ms budget floor: at 2000 fps it is 3x the frame.

## Fix (perf layer, no setting: vanilla-identical meshes and order; `MC_MESH_DEFER=0` and `MC_FILL_SHARE/MIN_MS/MAX_MS` for A/B)
1. `mesh_defer.rs`: a pick whose mesh is not done goes to a worker (`Pool::submit_front`) and waits; integrated in pick order when done (same frame's second
   pass or the next). Checked as every made-ahead mesh (copy == world), so the drawn mesh is byte-identical; only the frame moves (1-2 frames). Inline only
   for empty / no-column sections, a full pool, 3 stale copies, or 100 ms of waiting (starved workers). At most 4 x workers + 8 wait; marked-again sections leave.
2. `fill_budget`: share 2/3 of the frame **without its meshing** (was 0.4 of the whole frame), floor 0.5 ms (was 1.5), max 6 ms (same 6 ms at 60 fps).
3. `render_world::PreCull`: the occlusion masks + graph entry made on the mesh worker; used only with the renderer's own opaque map and seam setting.
4. `distance_sort`: std stable sort by distance + replay of the merges inside groups of near ties (<1/1024 apart); proof in the doc comment, test vs the old merge sort.

## Results (wall ms; quiet-PC runs; RD 32 "after" = same code without the last two small commits)
| build | RD | standing p50 / p99 | flight p50 | p99 | max | >4 ms | >16.7 ms | main-thread CPU p99 |
|---|---|---|---|---|---|---|---|---|
| before | 12 | 0.47 / 2.24 | 0.42 | 2.99 | 7.2 | 159 | 0 | 2.94 |
| after | 12 | 0.46 / 0.87 | 0.47 | 1.22 | 17.9* | 5 | 1* | 1.15 |
| before | 16 | 0.59 / 2.95 | 0.55 | 3.60 | 8.5 | 250 | 0 | 3.53 |
| after | 16 | 0.92 / 1.62 | 0.61 | 1.84 | 6.7 | 13 | 0 | 1.63 |
| before | 24 | 1.09 / 3.43 | 1.04 | 4.82 | 12.3 | 370 | 0 | 4.71 |
| after | 24 | 1.12 / 2.13 | 1.05 | 3.51 | 9.7 | 122 | 0 | 3.22 |
| before | 32 | 1.95 / 5.55 | 1.83 | 8.87 | 22.6 | 1064 | 23 | 8.60 |
| after | 32 | 1.92 / 3.60 | 1.73 | 6.12 | 26.5 | 522 | 7 | 5.85 |
(*one frame with 0.8 ms of CPU: the thread was off-core, not our work.) Three more interleaved A/B sets under another agent's concurrent bench (wall unusable):
main-thread CPU p99 before / after = 3.97 / 1.61, 5.08 / 2.34, 8.18 / 4.68, 18.2 / 9.5 (RD 12/16/24/32) and 4.90 / 1.70, 6.44 / 2.46, 9.60 / 5.05, 19.3 / 10.3.
**Fill time** (tp, ms to 90 % of the sections meshed): RD 12 5456 -> 5256, RD 16 4961 -> 5302, RD 24 8484 -> 6669, RD 32 9075 -> 9107 (20744 vs 14985 sections
in the 10 s); the join fill at RD 12-32 within 3 %. No slower.

## Open / decisions
- Not reached: max <= 4 ms. Left: RD 32 distance sort ~2.5 ms every 4 blocks (exact order kept; a worker sort would move the order by a frame - ask),
  `listed` 0.5-1.6 ms after each sort, `ticks` 2-4 ms on chunk-arrival ticks (client tick + `remesh` light notices), rare 100 ms-forced inline meshes.
- 60-144 fps machines: by the budget formula the same 6 ms at 60 fps, 3.2 ms at 125 fps (unit test `the_budget_follows_the_frame_between_its_bounds`);
  not measured on a weak machine (no frame cap / 2-core run in this slice).
- Edits stay inline (coordinator 2026-11-03): only fill picks (never compiled, not marked by a block change) wait for a worker; a section an edit dirtied
  (block change, its light, a server's block change: any compiled section, or Cause::Block) is meshed in its frame as before (`MeshQueue::pick_is_fill`).
