## D-pending: T10c - modifier HashSet capacity never shrinks; saving a living entity marks its equipment's attributes dirty

**What.**
1. `entity::ModList` replaces `Vec<AttrMod>` in every attribute's modifier list (`health_mods`, `speed_mods`, `follow_mods`,
   `kb_mods`, `reinforce_mods`, `attack_mods` of mobs and players). It keeps the insertion order and, per operation, the most
   elements that operation's `HashSet` (`modifiersByOperation`) ever held (`peak`; removals do not lower it). The table is 16
   buckets, doubled when a 13th (25th ..) element goes in; `of_operation(op)` iterates in Java's order (bucket of the table by
   `HashMap.hash(UUID.hashCode())`, a bucket in insertion order: a resize splits a bucket without reordering it).
   `java_modifier_order` (packets, NBT: `getModifiers()`'s fresh `HashSet`) uses the per-operation sets' iteration order as fill
   order. `computeValue` (`attribute_value`, `compute_value`: attack damage, movement speed, follow range, max health) now sums each
   operation in its set's iteration order, not the insertion order (the sums of operation 0 are not associative in `f64`).
2. `LivingEntity.writeCustomNbt` (and `writeNbtWithoutId` of a player) takes the modifiers of every stack in `getEquipment()` off
   the attributes and puts them on again: each is a `markDirty`, so a mob / player whose equipment has modifiers on maxHealth or
   movementSpeed (the trackable attributes) sends them next tick, and the modifiers come back last in their sets, stacks in slot
   order. `entity_nbt::save_effects(world, id, if_not_mount)` does it on the live entity and its `Riding` chain; `save_entity` is the
   NBT plus that. Called by: `touch_saved_tags` (the autosave / `save_all_chunks`: every entity of the loaded chunks, and the
   players), `unload_chunk_now` (the chunk's save), `touch_listed_tags` (the probe's per-tick `writeNbt`, no players) and
   `touch_player_tags` (the probe's per-tick player record). The NBT itself is still written from a copy without the equipment's
   modifiers (same bytes).

**Why.** Both were found by T10a (`t10a-np4-np5-probes.md`): `java_modifier_order` sized the table by the current count, and
`oracle_attrmod2` set the two dirty flags by hand.

**Alternatives.** Only record a "capacity" per list as a bare number (same thing, no type change: rejected, `Vec` would still
let `push` bypass it). Marking only the two dirty flags without the remove / add cycle (rejected: the re-adding reorders ties, which
the second packet shows).

**Evidence.** New `oracle_attrmod3` (`worldattrmod3`, `ScenarioAttrmod3`, 910 ticks, two players, six pigs, the autosave at 900):
pigs A / B / C (13 modifiers then two that tie in a 16-table: the order depends on the most the set held; C: per operation), pig D
(boots then held item: order flips at the autosave), pig E (maxHealth only: no speed packet), pig F (untracked attributes: no
packet), player 1 (helmet, then boots: the armour's slot order). All 910 ticks identical on both connections; with the old
table-by-current-size or without the autosave's cycle the test fails (checked by temporary patches on the GCP VM).
`oracle_attrmod2` passes with its hand-set dirty flags removed (it calls `save_entity`). `mc-core` unit test
`mod_list_tests`. Regression: mc-server + mc-core release, 892 passed.

**Open / unproven.** (a) A chunk unload also cycles, but the entities are removed before the tracker looks: no oracle shows it.
(b) The per-tick `enbt` probe's cycle (`touch_listed_tags`) is ported, but no golden has tracked equipment modifiers with the
hash on (it zeroes the live stacks' UUIDs). (c) Equipment `followRange` modifiers change `follow_mods` but not `nav.follow_range`
(the path search range): a pig with one wanders differently (seen at tick 593 of a first Attrmod3). (d) 8+ UUIDs in one bucket
(treeification, which resizes a table under 64) is not modelled.
