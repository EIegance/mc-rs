# vox-perf-2: more server perf for a big village (on top of vox-perf-1)

Same bench as vox-perf-1 (`town_bench_one_town_of_200`, guards on, Oracle, mean instructions per tick, median of 3, runs within 0.2 %). Villager cell hash identical in every
phase (a9bda78e / 6f4f5a0c / 5c9740f0 / f074d1a8), `village_state_after_n_ticks_is_unchanged_by_the_perf_rewrites` (constants from the original code) and all 2779 mc-core tests pass.

| scenario | vox-perf-1 | vox-perf-2 | change | vs original |
|---|---|---|---|---|
| day | 5,013,160 | 4,853,171 | -3.2 % | -8.1 % |
| dusk | 3,877,658 | 3,718,453 | -4.1 % | -10.4 % |
| night (guards) | 3,651,431 | 3,495,614 | -4.3 % | -10.9 % |
| siege (alarm) | 4,204,139 | 4,043,819 | -3.8 % | -9.7 % |

Changes (behaviour identical):
1. Entity working copy: the scratch list holds `Box<Entity>` (an `Entity` is 3712 bytes: the take from and the return to the scratch list were two memcpys of it per mob tick; libc memcpy
   was 4-5 % of the tick and is gone from the top of the profile).
2. New class bit `section_class::FLEE` on zombies, zombie pigmen and ocelots (entries are `MOB | FLEE`, every `MOB` query sees them as before; a mob's kind never changes). The villager's
   FleeZombie goal (every 3 ticks per villager) scans with the bit alone: a column without such a mob is skipped without walking its list (it walked every villager of the section and did a map
   lookup each).
3. `goal_selector_tick` no longer copies the active list every tick (the loop never changes it).
4. `vox_blocker` (per walking tick) visits the villagers of its box with `for_each_in_box_of` instead of building a Vec (same villagers, same order).

Left (each < 1 % or vanilla machinery): `push_away_fused` + `entities_in_box_of` (~6 %, vanilla entity push), `can_walk_on` / `blocking_type_raw` / `is_solid_block` (path and collision, ~10 %), `clone_light` (2.4-3.6 %,
field-wise copy of the 2.8 KB mob state), `vox_villagers_near` in the claim pass (~1.7 %), the claim rows list (0.9 %). Bench helper `TOWN_SIZES=1` prints the struct sizes.
