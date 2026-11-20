# RD80-MOVE-2: the region cull while the camera moves, and the adaptive translucent sort that was not worth it

Follows `rd80-move.md`. Same picture, no setting, no COMPAT bump (client only). Branch `rd80-move-2` (from `rd80-move`). Switches `MC_CP3_OFF=regsettle,regextra`
(both also put back at run time by `MC_GFX_DIFF=rd80_move`).

## Why the region cull cost 0.6 ms a frame while moving (still: 0.24, the memo skips most culls)
Two things, found with new spans (`cull_filter`, `cull_apply`, `cull_extra`, counters `#cull_cols`, `#cull_flagged`, `#cull_regions*`):
- `cull_filter` 0.44-0.48 ms: every frame the two threads planned all 26k loaded columns, nearly all of which `CullView::plan` leaves alone at its first test
  (a mirrored column whose region is wholly in or out of the frustum and whose flags already say so). A per-column test for 26k columns is the floor of a flat scan.
- `cull_extra` 0.12 ms (walking only): the columns that have flags but no chunk (`flagged_columns() > chunks.len()`) were listed every frame by a walk over the whole flag
  map with a chunk-table lookup of each key.

## Changes
- `regsettle` (`cull_regions.rs`, `MeshQueue::region_stamp`): the loaded columns are grouped by region of 8 x 8 columns. A region whose columns were all left alone by the first test,
  with a class (region box vs frustum) that is not `Straddle`, is "settled" at (class, stamp, window rows). The stamp is a number from a clock that `VisTable::store` / `release` /
  `resize` give the region whenever a mirrored column's (hidden, non-empty) masks change. The same class + stamp + column set (`sig`) again leaves all columns alone, so the region is
  skipped. `CullView::plan` returns how many columns it did not skip at the first test; only 0 settles a region. Regions are planned in two halves by column count (the two threads, as before).
  Same flags as the full cull: the test `skipping_settled_regions_leaves_the_flags_of_the_whole_cull` culls two queues side by side (compiles, recycles, camera and reach changes,
  columns that come and go); `MC_REGSETTLE_CHECK=1` plans the skipped regions in the game too and asserts they have no work.
- `regextra`: the list of flagged columns without a chunk is kept while neither the chunk set (`chunk_set_generation`, moves on every insert / remove) nor the flag columns
  (`MeshQueue::state_keys_generation`, new: moves when a column is added to `state` or dropped) changed.

## Adaptive translucent sort: tried, not landed
Start the sort from the last frame's order (per-slot places, keys put in that order, stable run-merging sort): same order result (test), but `t_wsort` walk 0.168 -> 0.150, fly 0.176 -> 0.204
(`rd80mv2-ab1.txt`): the scatter / gather passes cost what the sort saved. Reverted (user rule: nothing worse). `t_wsort` stays 0.15-0.2 ms.

## Measured
`rd80mv2_ab.py` (`U:/mcwt/reports/rd80mv2-ab2.txt`): PC, RTX 4060 Ti, 1080p, dist cross-build, dedicated server view 20 + far ring 80, 3 interleaved rounds, same exe, A = `regsettle,regextra` off.
Main-thread ms, medians (B lower in 3/3 rounds each): still 0.91 -> 0.75 (-18 %), walk 1.75 -> 1.30 (-26 %), fly 2.07 -> 1.56 (-25 %). p99 4.3/3.9, 6.8/6.3, 10.2/9.5; frames over 8 ms 3/5, 41/31, 161/126;
rt_work and gpu_ms unchanged (no draw changed). Spans (A -> B, still / walk / fly): `cull` 0.23 -> 0.06 / 0.63 -> 0.16 / 0.63 -> 0.17; `cull_filter` 0.22 -> 0.05 / 0.48 -> 0.11 / 0.45 -> 0.12;
`cull_extra` 0 / 0.12 -> 0.003 / 0.14 -> 0.004.
Check run (`MC_REGSETTLE_CHECK=1`, walk and fly, `rd80mv2-check.txt`): every skipped region planned too and found idle, no assert.
Picture gate (`front_to_back_diff.py --key rd80_move --n 600`, `rd80mv2-gate.txt`): village 593/600 (no-op floor 589), mountain 600, cave 600, water 598 (floor 598), view_water 600. The scenes have too few columns
for the region path (it needs 1500 loaded columns), so the proof of the same flags is the side-by-side test and the check run above.

## Left (>= 0.1 ms in the walk / fly profile, not touched)
`t_wsort` 0.17 / 0.18 (a plain keyed sort; see above), `t_list` 0.16 / 0.21, `l_water` colour pass 0.38 / 0.48 in all, `cull_filter` 0.11 / 0.12 (the cut regions), `ticks` 0.16.
