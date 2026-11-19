# RD80-MOVE: client main-thread CPU at render distance 80 while walking and flying

Follows rd80-cpu-1/2/3 (those cut the camera-at-rest case). Same picture, no setting, no COMPAT bump (client only; one counter in mc-core). Branch `rd80-move`.

## What scaled with movement (frame-log profile of the base exe, walk 0.22 b/tick and fly 1 b/tick, ms per frame)
The base profile (`U:/mcwt/reports/rd80-move-prof0.txt`) showed three costs that a still camera has little of but a moving one pays in full, and one that is big in both:
- `anim_catchup` 0.37 walk / 0.44 fly: the scan over every water/lava section (44k in the list) ran again each frame (the RD80-CPU-3 memo needs the visible epoch to stand).
- Translucent pass, `l_water` 0.79 / 0.88: the list of visible translucent sections was built twice a frame (colour pass and its depth-only twin), walking `by_layer[1]` in window
  order, reading every slot at random addresses (`t_list` 0.44-0.46); the sort scan `tsort` (0.16 / 0.24) asked every entry for a square root each frame (some entry is always nearly due, so
  the RD80-CPU-3 quiet slack never lasted while the eye moved).
- `be_spawn` 0.16-0.29 (`l_blockent`): `spawners_to_display_cached` looked up each of ~950 spawners (a 1.4 KB chunk bucket and two hashes each) every frame. Not movement-bound, but the largest single item left.

## Changes (switch = `MC_CP3_OFF=<name>`; run-time toggle `MC_GFX_DIFF=rd80_move` for the picture gate)
- `twinlist`: the depth-only pass of the translucent layer takes the colour pass' sorted list (`WSortCache::twin`: same cam, same ghost setting) instead of walking and sorting again.
- `tlistbits`: the sorted translucent list is made from `vis.bits & slot_log.present[1]` in slot order (sequential slot reads); the sort's tie-break is the slot's rank in the window's order
  (`listed.rank`), so equal distances come out in the order the old stable sort gave. `sort_far_to_near` now sorts 16-byte keys (`total_cmp` order as an integer, tie, index) and gathers once.
- `animfast`: per-sprite lists (`AnimSlots::by_bit`, `bits_of`): the catch-up asks each sprite it is behind with of the slots that sample it, the first visible one answers. Stale entries leave
  when a scan meets them. The scan is also memoised now when it is complete (`seen`; not when block particles show a behind sprite).
- `tsortdue`: each translucent entry is asked once and told when to be asked again (`quiet_slack`; the eye's path length is the clock, a min-heap of due path lengths); the sections that
  need a sort wait in `need` (nearest first, `max_jobs` a frame as before). Property test: no section that is not waiting has `moved_enough`, over a random walk with jumps and new entries.
- `spawnclean`: a call of `spawners_to_display_cached` that listed nothing is remembered with (chunk-set generation, block-entity generation, new `mc_core::chunk::spawner_read_generation`, map);
  the same numbers list nothing again. Not in `MC_LIST_CHECK` mode, not without a world generation.
- New frame-log spans `t_list`, `t_bits`, `t_render`/`l_water` (in `stress.py` SPANS), `be_shapes`, `be_spawn`, `be_occ`, `be_all`, `bs_refresh`, `bs_out`; counters `#anim_*`, `#spawners`, `#spawn_made`.
  Scripts: `rd80mv_profile.py` (every column of a scenario), `rd80mv_ab.py` (same-exe A/B, A = the five switches off).

## Measured (PC, RTX 4060 Ti, 1080p, dist cross-build of the tip, dedicated server view 20 + far ring 80, LOD on, MC_NO_FOCUS=1; 3 interleaved A B rounds, 0 other clients, below-normal half the cores)
Main-thread ms per frame, medians (`U:/mcwt/reports/rd80-move-ab3.txt`; A = the five switches off, same exe):

| scenario | main A -> B | B lower | p99 A / B | frames over 8 ms A / B | fps A / B | rt_work A / B |
|---|---|---|---|---|---|---|
| still (far80d) | 1.53 -> 0.98 (-36 %) | 3/3 | 5.3 / 4.5 | 36 / 7 | 299 / 300 | 2.29 / 2.25 |
| walk 0.22 b/tick (farwalk80d) | 2.72 -> 1.80 (-34 %) | 3/3 | 8.9 / 7.3 | 161 / 62 | 254 / 276 | 2.47 / 2.48 |
| fly 1 b/tick (farfast80d) | 3.18 -> 2.09 (-34 %) | 3/3 | 13.0 / 11.0 | 288 / 193 | 224 / 268 | 2.77 / 2.82 |

Spans (ms, A -> B; still / walk / fly): `l_water` 0.53 -> 0.17 / 0.79 -> 0.40 / 0.88 -> 0.52; `t_list` 0.47 -> 0.13 / 0.44 -> 0.18 / 0.46 -> 0.23; `anim_catchup` 0.11 -> 0.00 / 0.40 -> 0.00 / 0.45 -> 0.01;
`tsort` 0.00 / 0.16 -> 0.02 / 0.24 -> 0.09; `be_spawn` 0.16 -> 0.00 / 0.22 -> 0.01 / 0.29 -> 0.01. Not changed: `cull` (0.24 / 0.59 / 0.59, the region-classed column cull), `t_wsort`
(0.02 / 0.15 -> 0.17 / 0.17 -> 0.18: B's input is in slot order, not near-first order, which the stable sort liked; the keys sort made up for it).
`gpu_ms` reads 3.09 -> 3.12 / 3.09 -> 3.28 / 2.87 -> 3.00 (the GPU gets less idle time between frames; no draw changed, see the gate). Earlier base profile (other day, other load): walk 2.74, fly 3.37.
Run-to-run noise of A is large on this PC (fly A 3.43 / 2.73 / 2.43 in a first A/B of the same exe, B 2.29 / 2.20 / 2.22), so the table is from the second, quiet A/B; B was lower in every round of every A/B.

## Picture
`front_to_back_diff.py --key rd80_move --n 600` (`U:/mcwt/reports/rd80-move-gate.txt`): sg_village 589/600 (the no-op key `particle_culling` gives 589/600 on that scene: VK11 coplanar-tie noise, `rd80-move-gate-floor.txt`),
sg_mountain 600/600, sg_cave 600/600, water 597/600 (floor 598/600), view_water 600/600. Unit tests: the due schedule against `moved_enough`, the bitmap list against the window-order list
(ties, hidden section, twin), `sort_far_to_near` against the plain stable sort with a shuffled input and rank ties, the catch-up's per-sprite lists (existing tests adapted), the spawner memo.

## Decisions
- No setting (invisible, same picture); the kill switches are diagnostics like `MC_CP3_OFF` of the earlier slices.
- Not done: a faster `t_wsort` (keep the previous frame's order as input of an adaptive sort), the region cull (0.6 ms while moving, hierarchical already), `be_occ`.
