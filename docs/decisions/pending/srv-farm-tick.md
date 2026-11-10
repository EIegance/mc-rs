## D-pending: SRV-FARM-TICK - the entity working copy of a farm tick is not cut further (nothing landed)

**What.** Measured the `farm` phase (`remote.py perf --vm gcp --phases farm --probe-args "--mobs N" --rounds 1 --callgraph`, main 46927daac;
N mobs crammed in a sealed 3 x 3 cell, 1200 ticks) and ranked `tick_entity_with`'s copy costs from the collapsed stacks (percent of the
tick thread's samples; the gcp load was 18-65 during the runs, so shares, not wall time, are the figure).

| mobs | entities | mean tick ms | `entity_working_copy` | swap back (`mem::swap::<Entity>`) | copy + swap | of it `MobBase` clone | `push_away_fused` |
|---|---|---|---|---|---|---|---|
| 50 | 201 | 2.59 | 3.84 | 2.51 | **6.35** | 0.96 | 2.3 |
| 120 | 271 | 3.92 | 3.88 | 2.54 | **6.42** | 1.17 | 4.7 |
| 300 | 451 | 6.51 | 4.60 | 2.65 | **7.25** | 1.92 | 12.1 |

(ENT-COLLIDE's "~10 %" was before SP15 handed the goals / navigation / modifier lists over; they are 0.2 % now.)

**Why nothing landed.** The 6-7 % is the ceiling for removing the copy and the swap altogether, and that needs the "read view" split that SP15
named (who reads `entity_map[id]` while `id` ticks: kind, `base`, health, equipment, `tame`, variant ... of the stale state, ~150 `LivingBase`
fields to audit, 884 `Entity::PathMob(` sites). What is left without it is size: `size_of::<Entity>()` = 3648 bytes (= `PathMob`; `LivingBase`
1856, `EntityBase` 400, `dmd` 384, `horse` 232, `vil` 136, `MobBase` 152), so the swap moves 4 x 3.6 KB and the copy reads a cold 3.6 KB per
mob. Boxing the rare state (`dmd`, `horse`, `vil`: Entity -> about 2900 bytes) and a field-wise `MobBase::clone_from` would cut about a fifth of
the bytes, i.e. ~1-1.5 % of the tick (and the `MobBase` share is cache misses on the cold source that move into the tick body). Under the 3 %
rule, so no change. Boxing `PathMob` inside `Entity` (a pointer swap, also fewer cache lines for `find` 5 % in the entity table) would pay more but
touches 884 sites in three crates; not a farm-tick slice.

**Bigger farm costs seen** (120 mobs): `tick_chunks` / random ticks 26.7 % (`leaves_tick` 8.8 %), `animal_tick_inner` 30.9 % (movement and
`block_collisions_list` 7.9 %), `push_away_fused` 4.7 % (12 % at 300: the crowd push cap, SPX, default off, is the lever there).
No source change; the digest comparison was not needed.
