## D-pending: SP4 - the entity tick reuses the buffers of the copy it replaces

**What.** `World::tick_entity_with` ticks a working copy of the entity (the map keeps the old state for others to read). The
copy used to be `entity_map[&id].clone()`, a fresh allocation of every goal list, modifier list, modifier name, path and so on per
entity per tick. Now `entity_working_copy` takes an entity of the same variant from `World.entity_scratch` (the old copy that
`entity_map.insert` returned on an earlier tick, kept by `entity_scratch_put`, at most 32) and overwrites it with `clone_from`.
`Entity`, `PathMob`, `LivingBase`, `EntityBase`, `GoalSelector`, `TargetSelector`, `Navigation`, `Path`, `ModList`, `AttrMod`
and `JString` have a hand-written `Clone` whose `clone_from` copies field by field and reuses the `Vec` / `String` capacity.
Every other variant (and a missing or different scratch) falls back to a plain `clone`.

**Why this is behaviour-identical.** `clone_from` produces the same value as `clone` (it assigns every field; the three big
structs name every field in a destructuring pattern, so a new field is a compile error until `clone_from` copies it). The old-state
semantics are unchanged: the map still holds the old copy while the tick runs. Only allocation moves. Test
`mc-core/tests/entity_clone_from.rs` compares the Debug text of `clone_from` into stale scratch copies (other mobs, older states,
more or fewer modifiers) against `clone` on ten ticking mobs for 120 ticks.

**Alternatives.** `Rc`/`Arc` for the path nodes and modifier names (a type change across `ai.rs` / `entity.rs`; left for later:
`Goal`'s `Option<Path>` still allocates when a goal holds a path). Pooled collision lists (`block_collisions_list` showed under
0.1 % allocator time in a dwarf call-graph profile, not worth the 22 call sites). `entities_in_box`'s `Vec` belongs to SP5.

**Evidence.** `remote.py perf --vm aws --rev b5fe9032 --rev e7d09e23 --rounds 5`: busy mean tick 24.61 to 23.04 ms (+6.4 %), B quicker
in 5 of 5 rounds, p95 +2.0 %; crowd +0.6 % (noise). The AWS VM was shared (load 35), so absolute times are high.
