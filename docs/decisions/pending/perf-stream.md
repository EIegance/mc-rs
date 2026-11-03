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

# PERF-STREAM-2 (2026-11-03): the sort off the frame thread, far and neighbour re-meshes wait for a worker

**Bench**: same as above (`load_hitch_bench.py run`, fly 25 s, window = path ticks 500..999, the end-of-path re-window at 1000 left out), vulkan + perf layer,
PC, 2 interleaved rounds before (= d1791160d) / after, wall ms per frame. `tp` for the fill time. Spans added for the tick / chunk-update parts (`t_*`, `ev_*`,
`take_next`, `defer_*`, `integrate`, `collect_dirty`, `ahead_start`).

## What took the frame at d1791160d (flight, RD 32; frames > 5 ms: 843)
`mesh_inline` + `mesh_upload` + `rp_sink` (re-meshes of compiled sections: 8968 `Block` re-meshes and 5831 neighbour re-meshes in 25 s, all inline),
`sort_dist` 3-6 ms + `listed` 0.5-1 ms on each 4-block trigger, `sort_chunks` 1.3-2 ms every 16 blocks, `ahead_predict`, `ticks` 2-4 ms (chunk apply ~1 ms + events).

## Changes (no setting; perf layer only, `MC_SORT_ASYNC=0` turns the first off for A/B)
1. `render_world::AsyncSort`: after `sort_chunks` (slots recycled on the frame thread, as before) the slots' origins + "has a list" bits + the old order go to a
   worker, which makes the distances, runs `distance_sort` (same function, same order as the frame thread's) and builds `rank` and the per-layer lists; the frame
   thread takes the answer in the next frames' first pass (`take_async_sort`) and patches in the lists that came or went meanwhile. No second job while one is out;
   a `reload` drops a stale answer; the first sort of a window is made at once. Slots that lose their list stay in the layer list until the next order (the passes skip
   `list == 0` anyway), which saves a tail move per recycled slot.
2. `MeshQueue::remove_picked`: a re-meshed compiled section also counts as fill (may wait for a worker, old mesh drawn meanwhile) when it was marked by a chunk coming or
   going next to it (`Own`, `Neighbour`, `Unload`, `Biome`, `Bands`), or by a `Block` / `Light` change farther than `EDIT_REACH` = 32 blocks from the camera
   (and a never-compiled section marked `Block` that far). Within 32 blocks block / light changes stay inline: the player's reach is 6.

## Results (2 rounds each; p99 / max in ms; "off-core" = a single frame with < 2.5 ms of CPU)
| RD | build | p50 | p99 | max | > 4 ms | > 8 ms | > 16.7 ms |
|---|---|---|---|---|---|---|---|
| 12 | before | 0.76 / 0.53 | 3.35 / 2.93 | 7.4 / 21.3 | 169 / 113 | 0 / 1 | 0 / 1 |
| 12 | after | 0.71 / 0.58 | 1.57 / 1.42 | 5.0 / 5.1 | 4 / 11 | 0 / 0 | 0 / 0 |
| 16 | before | 0.69 / 0.64 | 3.68 / 3.52 | 9.1 / 8.6 | 207 / 220 | 3 / 1 | 0 / 0 |
| 16 | after | 0.59 / 0.80 | 2.02 / 1.99 | 17.2* / 20.6* | 12 / 20 | 1 / 1 | 1* / 1* |
| 24 | before | 1.25 / 1.13 | 5.47 / 5.19 | 17.5 / 10.1 | 469 / 464 | 21 / 13 | 1 / 0 |
| 24 | after | 1.27 / 1.14 | 3.56 / 3.33 | 7.8 / 9.1 | 107 / 78 | 0 / 1 | 0 / 0 |
| 32 | before | 1.96 / 2.17 | 8.56 / 9.62 | 19.1 / 18.0 | 1094 / 1203 | 130 / 196 | 2 / 3 |
| 32 | after | 1.95 / 2.12 | 6.35 / 6.60 | 13.2 / 15.4 | 605 / 671 | 29 / 29 | 0 / 0 |
(*off-core frames, 0.9 / 2.5 ms of CPU, not our work.) Main-thread CPU p99 before / after: RD 12 3.2 / 1.3, 16 3.5 / 1.7, 24 5.0 / 3.1, 32 8.8 / 6.0.
**Fill time** (tp, 3 teleports, ms to 90 % of the sections meshed; before -> after): RD 12 5162 -> 5453, 16 5185 -> 5171, 24 6754 -> 6775, 32 9221 -> 9327; sections meshed
in the 10 s: 4084 / 7027 / 14482 / 21794 -> 4101 / 7098 / 14382 / 21583. Within the run-to-run noise (the 50 % mark moves +-10 %). Not slower.

## Open / for the coordinator
- **Decisions to confirm**: (a) the draw order of the window follows the sort 1-3 frames late (the camera has moved centimetres; meshes and the set of drawn sections are
  unchanged); (b) "edits stay inline" is narrowed to changes within 32 blocks of the camera, plus nothing else changed for fill; the world's own far updates (water, growth,
  a server's far block changes, 9000 `Block` re-meshes per 25 s flight into new terrain) and neighbour re-meshes wait for a worker (a frame or two, old mesh meanwhile).
  `EDIT_REACH` is one constant (`mesh_queue.rs`).
- Not reached: max <= 4 ms at RD 24/32. What is left at RD 32 (frames > 5 ms: 436): `updatechunks` (the fill budget is 2/3 of the frame by design; `ahead_predict` 0.3 ms,
  `integrate`, `defer_rush`, `take_next`, ~0.6 ms per big frame is not in any span), `sort_chunks` 1.2-1.6 ms every 16 blocks (recycling ~1050 slots: sink removals + hash
  work per slot, must stay in the frame that moves the window), `graph` 0.5-1 ms (the walk audit every 3rd frame), `ticks` 2-4 ms on the frames that apply a chunk
  (~1 ms insert + ~0.5 ms notify per chunk, 1 ms/frame budget, at least one chunk a frame).
- Item 3 (client tick per arriving chunk) was measured, not changed: it is the chunk apply itself (`net_apply_chunk` ~1 ms) + `chunk_notify` / biome notices ~0.5 ms; ticks
  are 3.5 % of the flight's time. Spreading it further would slow the chunk intake.
