# bench-siege-cost: the server cost of guards + Cleric minions + ragdolls in a village siege (2026-11-23)

Bench: `crates/mc-server/tests/siege_bench.rs` (real `Server::tick`, one watching player; tests only, no behaviour change). 40 villagers (8 guards, 4 with bows, 2 master
Clerics), night, 100 calm ticks then a 24-mob wave (12 zombies, 6 skeletons, 5 spiders, 1 creeper) at the east edge, 500 siege ticks. Run on ovh (PMU there):
`python -I tools/scripts/remote.py test --vm ovh --summary -- --profile release -p mc-server -k siege_bench_table --env SIEGE_BENCH=1 [--env SIEGE_PERF=1] [--env SIEGE_WAVE=3] [--env SIEGE_ONLY=on,minions]`
(`SIEGE_PERF=1`: flat perf profile of the siege window + the samples of its most expensive tick; the table panics with its text, which the runner prints).

| Minsn per tick (user instr, tick thread) | calm mean | siege mean | p99 | max | peak minions / corpses |
|---|---|---|---|---|---|
| overhaul off | 1.88 | 2.49 | 6.3 | 7.1 | 0 / 0 |
| on (minions off) | 3.47 | 3.15 | 20.9 | 42.7 | 0 / 0 |
| + minions | 3.47 | 3.15 | 15.7 | 29.7 | 2 / 0 |
| on + ragdolls (odds 1, player kills 1 mob / 10 ticks) | 3.47 | 6.55 | 14.7 | 18.9 | 0 / 14 |
| + minions + ragdolls | 3.47 | 8.08 | 18.2 | 25.4 | 2 / 14 |

Wave x3 (72 mobs): mean 4.0 / 5.7 / 5.3 / 12.1 / 13.2, max 17 / 43 / 43 / 49 / 49. 50 ms of tick-thread time is 205-420 Minsn on the VM (4.1-8 Ginsn/s by load): no tick
comes near it (worst 49 Minsn, about 3.5-4.5 ms CPU). The guards' and minions' own cost is in the noise next to path searches; the ragdolls are the only item that stacks.

Hotspots (perf, flat, siege window): off / on / minions: `World::tick_server` 11-13 %, `ai::can_walk_on` 6-8 %, `blocking_type_raw` 3-8 %, `BlockMemo::slot` 5 %,
`animal_server_tick_ai` 4 %, `get_precipitation_height` 3.5-4.5 % (also with the overhaul off), `find_path_gates` 3.5 %. The `on` spike ticks (30-43 Minsn, 132-153 and 315) are
path-search bursts (`blocking_type_raw` 27 %, `BlockMemo::slot` 21 %, `find_path_gates` 16 %, `Search::shift_down` 8 % of the spike tick) as the wave meets the guards.
Ragdolls: rapier is about a third of the window (`contact_with_twist_friction` solve / builder 8.6 + 5 %, `run_worker` 4.9 %, `joint_velocity_constraint` 4.6 %,
`joint_constraint_helper` 3.9 %), +5 Minsn per tick with 14 corpses alive (about 0.35 Minsn per corpse per tick, a corpse lives up to CORPSE_MAX 600 ticks).

Cheap fixes, NOT implemented (brief): (1) cap the live mob corpses (say 6; the oldest goes to the vanilla death) or sleep a corpse once it is still for ~20 ticks
(`CORPSE_REST`); (2) spread the wave's first path searches over ticks (the `path_budget` already exists: a lower per-tick cap flattens the 30-43 Minsn bursts at the cost of a
slower first reaction); (3) `get_precipitation_height` per mob per tick looks cacheable per column (vanilla cost, not ours).

Decisions: the bench player does the ragdoll kills (the dice only runs for a player's kill: guard kills never ragdoll); a cleric needs its workstation block or the first evaluation
makes it Unemployed (no cast); the village needs door records or vanilla drops the village record. The scene is small (about 100 entities): a 200-villager town (town bench) is the
bigger risk for the overhaul, not the siege.
