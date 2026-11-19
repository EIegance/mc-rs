# srv-perf-ent2: the per-entity per-tick swap / copy of the server tick (behaviour identical, no setting)

Base = srv-perf-ent f492e90ef. Tick-thread user-space instructions per tick on the oracle VM (perf_event_open), medians of 3 runs
(`town_bench_one_town_of_200`; farm / survival: see below). Every villager cell hash of the town bench is identical to the base
(4377d0e1 / 87bfa20a); 133 soak / crowd / mob tests pass (crowdsoak 1-3, soak, mpsoak, edgesoak, savesoak, bordersoak, portalsoak, dmd_*crowdsoak ...).

| scenario | instr/tick base f492e90ef | new | change | Mcycles/tick base | new | change |
|---|---|---|---|---|---|---|
| town 1x200 day | 3,731,256 | 3,505,865 | -6.0 % | (cpu us 406 -> 390) | | |
| town night | 3,055,764 | 2,808,655 | -8.1 % | | | |
| town alarm (20 zombies) | 3,677,744 | 3,408,762 | -7.3 % | | | |
| srv-farm (420 mobs + 20 hoppers) Minsn | 24.749 | 26.220 | +5.9 % | 11.765 | 11.637 | -1.1 % (wall 3.261 -> 3.218 ms) |
| survival fly Minsn | 58.955 | 58.758 | -0.3 % | 23.283 | 23.087 | -0.8 % |
| survival crowd | 109.417 | 108.638 | -0.7 % | 51.396 | 50.593 | -1.6 % |
| survival busy (2460 entities) | 78.686 | 76.662 | -2.6 % | 44.011 | 44.406 | +0.9 % |
| survival tnt | 107.508 | 105.247 | -2.1 % | 58.891 | 59.570 | +1.2 % |

Town: 3 runs each, identical within 0.02 %; villager hashes identical. Farm / survival: 5 interleaved A/B rounds on the oracle VM, medians. Spread of the BASE's cycles
over the three 5-round series I ran: farm 11.71-11.85 (+-0.6 %), crowd 51.2-51.5 (+-0.3 %), busy 44.0-45.0 (+-1.1 %), tnt 57.95-58.89 (+-0.8 %): every cycle change in the
survival rows is inside it (the first 2-round series' "busy +3.8 %" was noise: the 5-round series gave -1.0 % and +0.9 %).
The one real regression of the box was the farm: with the mob behind `Box<PathMob>` a read through the entity map is two dependent loads, and `push_away_fused`
(one lookup per neighbour in the lists) went from 23.5 % to 26.4 % of the samples: cycles +3.0 % (11.711 -> 12.058, wall +2.7 %, every round slower, instructions -2.2 %).
Fix (change 3): the lookups run 4 entries ahead of the visits (ring of 8) and prefetch the mob's box: the slot misses overlap. It costs instructions (+5.9 % in the farm, ~20 per
neighbour visit, about 100k visits per tick) but the farm is now -1.1 % in cycles and wall time. Variants measured on the farm (instr / Mcycles): plain box 24.20 / 12.06;
batches of 16 + 4 prefetches 25.54 / 11.93; ring + 1 prefetch (kept) 26.22 / 11.64; ring without prefetch 25.83 / 11.75.

Changes (all pure: same answers, same RNG draws, same order; what other entities read of an entity during its tick is still the pre-tick state):
1. `Entity::PathMob(Box<PathMob>)` (was inline, 3712 B, as `Player` already is boxed). The tick's working copy used to be swapped with the map's entity
   (`mem::swap` of 3.7 KB, ~7 % of a 200-villager tick); a mob swap is now two pointers. Every `Entity` move (spawn, remove, transfer, unload) is smaller too.
   The working-copy semantics are untouched: the map keeps the old state (heavy `Held` fields handed over as before), the tick runs on the copy.
   188 files changed, nearly all `Entity::PathMob(m)` constructors (`Box::new`) and tests.
2. The mob AI context (`AnimalCtx`) takes `tame`, `vil` (villager state: trade offers, name) and `dmd` out of the working copy and puts them back,
   instead of cloning them in and overwriting them out (`dmd` is a 432 B Option moved only when set).
3. `push_away_fused` (the crowd push scan): table lookups 4 entries ahead of the visits, with a prefetch of the mob's box (see above). Same visit order, same pushes,
   same RNG draws (an `unsafe` raw slot pointer between the lookup and the visit; nothing inserts into or removes from the map in between).

What is left (town day profile, after): `PathMob::clone_light` 4.3 % (~150 scalar `clone_from`s of `LivingBase` / `EntityBase`), the equipment slice clone 1.5 %,
`exchange_heavy` 0.8 %; `mc_jvm::soft_math::div_small` shows 4.9 % in a profiled run but is the one-time 65536-entry `MathHelper` sin table (startup, not per tick).
Not done: a bulk memcpy of the scalar fields (unsafe, needs every owning field taken out first), and "copy only what others read" (the readers of an entity
mid-tick are unknown: 2300 `entity_map` sites; the `Held` hollow-read panic is the only detector and its coverage is the soaks).
