# srv-perf-3: server tick in a big village (behaviour identical, no setting)

Base = origin/main 7983f6b6e. Bench `town_bench_one_town_of_200` (`TOWN_BENCH=day,dusk,night,alarm TOWN_GUARDS=1`), oracle VM (PMU), mean tick-thread user-space
instructions per tick. Villager cell hashes identical in every phase (day 77c69b41.., dusk b01a523d.., night e4426e8b.., alarm 1d84e5e2..).

| scenario | base | after | change |
|---|---|---|---|
| day | 3,733,914 | 3,558,783 | -4.7 % |
| dusk | 3,164,532 | 2,984,800 | -5.7 % |
| night (guards) | 3,388,067 | 3,160,996 | -6.7 % |
| siege (alarm) | 5,781,948 | 5,547,752 | -4.1 % |

Farm / survival (`remote.py perf --vm oracle`, 5 interleaved A/B rounds, instructions Minsn/tick base -> after): hall (farm) 6.2869 -> 6.2386 (-0.8 %), crowd 107.820 -> 107.740
(-0.1 %), busy 41.441 -> 41.192 (-0.6 %), tnt 83.305 -> 83.044 (-0.3 %). Cycles (not the judged figure): hall -0.45 %, crowd +0.27 % quicker, busy ~0, tnt -1.0 %
(round spread +-0.5-1 %): nothing is slower in instructions.

Profile of the base (flat; no call graph is possible on the VM build: dwarf unwinding gives garbage): `clone_light` 4 %, `compute_value` + `ModList::of_operation` +
`realloc` ~5 % together (night), `vox_villagers_near` 1.7-2 %, `entities_in_box_of` 1.4-3 %, collision / path machinery 15 %. A call-site census of
`entities_in_box_of` (temporary `#[track_caller]` counters, not kept) over 400 day ticks: the claim pass's villager list = 1041 calls x 188 ids, `vox_guard_cands` = 8350 calls x 7.6 ids.

Changes (all pure, same answers, same order):
1. `compute_value` (every movement-speed / follow-range / attack read of a mob): `of_operation` built and sorted a `Vec` per operation, three per call. Now: no modifier -> the base;
   a set of at most one modifier is visited straight (`ModList::for_each_of_operation`), a set of two or more takes the old sorted path (Java HashSet order is kept). Test
   `compute_value_matches_the_of_operation_loops` (bit for bit vs the old loops, 0..29 modifiers of random operations, NaN / inf bases).
2. `vox_claimed` rows (claim pass, once per pass): `for_each_in_box_of` instead of `vox_villagers_near` (Vec of ids) + a second map lookup per id.
3. `vox_guard_cands`: `for_each_in_box_of` instead of the id list + lookup per id.
Bench helper: `TOWN_PERF_CALLERS=sym,..` (with `TOWN_PERF=cg`) prints perf's callers of a symbol (useless without frame pointers, kept for a build that has them).

Left: `clone_light` 4 % (the entity working copy), `push_away_fused` 1.6-4.8 %, collision (`block_collisions_into`, `move_collide`, `move_tail_collide` ~10 %), path (`blocking_type_raw`, `can_walk_on`).
