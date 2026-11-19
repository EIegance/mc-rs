# vox-perf-1: server-side perf of a big village (200 villagers, guards, zombies)

Bench: `town_bench_one_town_of_200` (`TOWN_BENCH=day,dusk,night,alarm TOWN_GUARDS=1`), Oracle VM (PMU), mean user-space instructions per tick (vox_tick + tick_entities),
median of 3 runs (each run within 0.02 %). Scenarios: day 6100..6500, dusk 11600..13100 (gather / walk home), night 14100..14500 with every 4th villager a guard on duty,
siege = night + 20 zombies at the plaza (`alarm`). Villager cell hash of each phase identical before / after (day a9bda78e, night 6f4f5a0c, alarm 5c9740f0, dusk f074d1a8).

| scenario | before | after | change |
|---|---|---|---|
| day | 5,283,684 | 5,013,160 | -5.1 % |
| dusk | 4,150,786 | 3,877,658 | -6.6 % |
| night (guards) | 3,922,367 | 3,651,431 | -6.9 % |
| siege (alarm) | 4,476,399 | 4,204,139 | -6.1 % |

Hot spots (perf record on instructions:u, flat self shares, same in all four scenarios; the profile is flat, VOX's own code is ~12 % of the tick, the rest is the vanilla
entity / physics / path machinery): `GoalSelector.canUse` (`goal_can_use`) 4.4-5.7 %, `vil_goal_can_start` 3-3.8 %, `clone_light` 2-3 % (entity working copy),
`vox_villager_tick` incl. 5-7 % (claim pass: `vox_claimed` 1.7-1.9 %, `vox_villagers_near` 1.6 %, ClaimRow list 0.9 %), `blocking_type_raw` / `can_walk_on` 2-6 % (paths).
The first night run (14000..14100, world warm-up) also shows the POI build (`vox_poi_build`, SipHash maps) at ~7 %: a one-off per chunk, not steady state.

Changes (behaviour identical):
1. `goal_can_use` loops over the active goals (usually 1-3) instead of all goals x `active.contains` (same boolean, no RNG): about 4-5 % of the tick.
2. `vox_claimed` row test: the cheap `job == Some(pos)` / `bed == Some(pos)` compare first, the box test only for the rows that match: ~0.5 %.

Proof: new `village_state_after_n_ticks_is_unchanged_by_the_perf_rewrites` (60 villagers incl. guards, a day, a dusk, a night with 8 zombies; hash of every mob's cell, velocity,
health, path state and the Debug of its VOX record) against constants captured on the code before; the 693 `vox` tests; the bench hashes above.

Not done (left): `vil_goal_can_start` self cost (vanilla village door / wander goals), `vox_blocker` / `vox_villagers_near` allocating a Vec per walking tick (~3 %), the entity
working-copy clone (`clone_light`, 2-3 %). Bench helper: `TOWN_PERF=1|cg` (needs `sudo -n perf` on the VM) prints the per-run profile into the panic text.
