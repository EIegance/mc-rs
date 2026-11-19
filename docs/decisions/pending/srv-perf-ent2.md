# srv-perf-ent2: the per-entity per-tick swap / copy of the server tick (behaviour identical, no setting)

Base = srv-perf-ent f492e90ef. Tick-thread user-space instructions per tick on the oracle VM (perf_event_open), medians of 3 runs
(`town_bench_one_town_of_200`; farm / survival: see below). Every villager cell hash of the town bench is identical to the base
(4377d0e1 / 87bfa20a); 133 soak / crowd / mob tests pass (crowdsoak 1-3, soak, mpsoak, edgesoak, savesoak, bordersoak, portalsoak, dmd_*crowdsoak ...).

| scenario (instr/tick; Mcycles/tick for the cache check) | base f492e90ef | srv-perf-ent2 | change | cycles |
|---|---|---|---|---|
| town 1x200 day | 3,731,256 | 3,482,741 | -6.7 % | (cpu us 406 -> 384) |
| town night | 3,055,764 | 2,807,559 | -8.1 % | |
| town alarm (20 zombies) | 3,677,744 | 3,404,097 | -7.4 % | |
| srv-farm (420 mobs + 20 hoppers) Minsn | 24.749 | 24.199 | -2.2 % | +1.1 % |
| survival fly Minsn | 58.958 | 58.772 | -0.3 % | +0.7 % |
| survival crowd | 109.417 | 108.638 | -0.7 % | +1.3 % |
| survival busy (2460 entities) | 78.685 | 76.663 | -2.6 % | **+3.8 %** (tick wall +3.8 %, IPC 1.775 -> 1.665) |
| survival tnt | 107.508 | 105.249 | -2.1 % | +0.7 % |

(town: 3 runs each, deterministic within 0.02 %; farm 3 rounds, survival 2 rounds, A/B interleaved on the oracle VM.) Villager cell hashes identical.
CAUTION (not an instruction count, so outside the stated rule): in the cache-bound scenarios the mob state now sits behind a pointer, so a read through the entity
map is two dependent loads (table slot, then the box): fewer instructions but more cycles in `busy` (+3.8 %), +1 % in the farm / crowd. The town (200 mobs, ~0.8 MB) is
faster in time as well (-6 %). If the busy regression matters, the follow-up is to make the whole `Entity` small (box the other big variants) so the table is dense.


Changes (all pure: same answers, same RNG draws, same order; what other entities read of an entity during its tick is still the pre-tick state):
1. `Entity::PathMob(Box<PathMob>)` (was inline, 3712 B, as `Player` already is boxed). The tick's working copy used to be swapped with the map's entity
   (`mem::swap` of 3.7 KB, ~7 % of a 200-villager tick); a mob swap is now two pointers. Every `Entity` move (spawn, remove, transfer, unload) is smaller too.
   The working-copy semantics are untouched: the map keeps the old state (heavy `Held` fields handed over as before), the tick runs on the copy.
   188 files changed, nearly all `Entity::PathMob(m)` constructors (`Box::new`) and tests.
2. The mob AI context (`AnimalCtx`) takes `tame`, `vil` (villager state: trade offers, name) and `dmd` out of the working copy and puts them back,
   instead of cloning them in and overwriting them out (`dmd` is a 432 B Option moved only when set).

What is left (town day profile, after): `PathMob::clone_light` 4.3 % (~150 scalar `clone_from`s of `LivingBase` / `EntityBase`), the equipment slice clone 1.5 %,
`exchange_heavy` 0.8 %; `mc_jvm::soft_math::div_small` shows 4.9 % in a profiled run but is the one-time 65536-entry `MathHelper` sin table (startup, not per tick).
Not done: a bulk memcpy of the scalar fields (unsafe, needs every owning field taken out first), and "copy only what others read" (the readers of an entity
mid-tick are unknown: 2300 `entity_map` sites; the `Held` hollow-read panic is the only detector and its coverage is the soaks).
