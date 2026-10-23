## D-pending: SP15 - a mob's heavy fields are handed to its tick's working copy, not cloned

**What.** `tick_entity_with` ticks a working copy of the entity while the map keeps the pre-tick state (others read it). For a `PathMob`
the copy cloned everything. Now the fields that cost most to clone (`nav`, `goals`, `targets`, and `LivingBase`'s six `*_mods`
`ModList`s) are `Held<T>` (entity.rs): the working copy takes the real value by `mem::swap` (`PathMob::exchange_heavy`) and the map's
entity keeps a hollow husk (flag `hollow`) until the end of the tick, when `insert` replaces it. Reading, writing or cloning a hollow
`Held` panics ("SP15: a heavy part ... was read through the entity map"). Everything else is cloned as before
(`clone_light`); `Clone::clone_from` is still the full clone (`clone_light` + `clone_heavy`). A panic in the tick body is caught,
the heavy fields go back to the map's entity (`entity_tick_unwound`) and the panic goes on, so the crash save reads a whole mob.
`check_block_collisions` syncs the live `EntityBase` into the slot with `clone_from` instead of `clone`.

**Why.** Re-measured on 5bc5323e with `--callgraph --phases fly crowd busy tnt`: `entity_working_copy` is 14.35 % (busy), 13.64 % (tnt),
4.73 % (crowd), 1.93 % (fly) of the tick thread, not the 5.15 / 3.23 / 6.30 % of `sp13-entity-working-copy-not-landed.md`: that note ran
`--phases busy tnt crowd` without `fly`, so `busy` had 294 entities instead of 2910 (my first run of it reproduced its numbers). Of the
14.35 %, `ModList` 4.0 (+ `JString` 1.3), `GoalSelector` 2.4, `Navigation` 0.7, `TargetSelector` 0.6. After: 6.32 / 6.42 / 2.17 / 0.69 %.

**The audit (who reads `entity_map[id]` while `id` ticks).** A temporary `EntityTable` wrapper (not landed) recorded every access to the
ticking id's slot with a backtrace over the whole suite (2624 tests, aws, release). Reads of the slot: `get_collisions_for` (the mover's
kind), `check_block_collisions` (writes the live base into the slot), `entities_in_box_scan` / `items_in_box` / `crystals_in_box` (kind,
`base.shape`, dragon parts), target selectors and villager goals (`entity_map.get(&id)` per box hit, kind / `is_undead` / variant),
`entity_or_ghost` (kind, `removed`, health, tame), explosions (shape, source position, knockback write that the end-of-tick insert
overwrites), pressure plates / rails (variant), `display_item_name` (equipment), `hazards.rs:151`. The audit records the slot, not the
field; the guard does the field: with the `Held` fields in place the whole suite passes, so no test reads the six modifier lists, the
goals, the targets or the navigation of the ticking mob through its slot (they are reached through the tick's own `&mut`s). Static
review of the remaining cross-entity users (`golems.rs:436`, `pig_ride.rs:149/155` (player action, the pig is not ticking), `leash.rs`,
`dimension.rs` (clones of working copies)) agrees. The `Held` panic makes any missed path loud instead of silently wrong.
Players are never handed over (their copy is the full clone). The wholesale removal of the clone is not possible: the queries above
read `kind`, `base`, `health`, equipment, `tame` ... of the stale copy (and `get_collisions_for` etc. do so for the entity itself).

**Alternatives.** `Arc<str>` names / COW `ModList` (SP13): 1.5-2 % at best, touches 34 sites. A placeholder entity in the slot: the
reads above need the real stale `kind` / `base` / `living` scalars. Hollowing the scalar remainder (`LivingBase` 1.4 + `PathMob` 1.4
self, equipment 0.8): needs a per-field audit of those reads and is mostly cache misses that would move into the tick.

**Evidence.** `testpar --profile release`: 2624 passed, 0 failed (all goldens unchanged). `remote.py perf --rev 5bc5323e --rev c8a23889
--rounds 8 --phases fly crowd busy tnt` (aws, interleaved): busy +5.4 % mean (cpu 16.51 -> 15.63 s), tnt +4.2 % (5.37 -> 5.14 s),
crowd +1.3 %, fly +0.3 %. `perf_serve.py vm --bots 12` (6 min, portals, fights): no panic, working copy 3.84 % of the tick thread.
