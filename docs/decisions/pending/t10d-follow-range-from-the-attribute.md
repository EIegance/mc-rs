## D-pending: T10d - every followRange read comes from the attribute's value; the probe's hash zeroes the live stacks' UUIDs

**What.**
1. `Navigation.follow_range` (a copy of the attribute made at spawn / NBT load, never refreshed by equipment) is gone.
   `LivingBase::follow_range()` = `computeValue(follow_base, follow_mods)` clamped to 0 .. 2048 (`RangedEntityAttribute`), read where
   vanilla reads `getEntityAttribute(FOLLOW_RANGE)`: `PathNavigation.getFollowRange` (`nav_move_to`, `nav_find_path_xyz`,
   `nav_find_path_entity` in `ai.rs`) and `TrackTargetGoal.getFollowRange` (`targets.rs`: `ActiveTargetGoal.canStart`'s box,
   `shouldContinue`, the revenge / hurt-by goals). The "Random spawn bonus" / zombie bonus sites no longer recompute a cache.
   `Navigation::new()` lost its argument. The zombie reinforcement reads only `spawnReinforcements`, not the follow range.
2. Test support: `World::touch_listed_tags` (the probe's per-tick `writeNbt`) also zeroes the UUIDs in the live stacks' tags
   (`EnbtProbe.zeroUuids` runs over the compound `writeNbt` filled, whose `tag` children ARE the live stacks' tags). From then on
   `getAttributeModifiers()` skips them (a zero half-UUID is ignored), so a stack's modifiers leave the attributes at the next tick's
   equipment sync (previous copy has the real UUIDs, the live tag zeros: a change) and the tracker resends the equipment.
   `compare_enbt` skips ticks marked `enbtoff i:tick` (a scenario can switch the hash on and off).

**Why.** T10c saw a pig wander differently (tick 593 of a first Attrmod3): the search range ignored an equipment modifier.

**Evidence.** `oracle_attrmod4` (`worldattrmod4`, `ScenarioAttrmod4`, 560 ticks; a roofed corridor in the air 500 blocks east with a
gap in the floor): six zombies 44 blocks out (past the base range 40) with followRange stacks (helmet op 0, held op 1, boots op 2, a
mix; ranges 0.03 above, 0.03 below = the target flaps, 1 below), one swapped at 100 / 140; twelve pigs with ranges 1 .. 40 (their
wander while age < 100); `save-all` at 200; the hash on at 250 .. 339; the operator leaves at 360 (the zombies despawn, the
pigs' chunks unload) and returns at 470 (the pigs are read back with their stacks). Identical on both connections and every entity.
Killed by temporary patches on the GCP VM: `follow_range()` ignoring the modifiers (fails at tick 30), only `targets.rs` or only
`ai.rs` reading the base (tick 15), no UUID zeroing (tick 251: the equipment packets).

**Findings (not bugs).** (a) A chunk unload's cycle is unobservable: the entities are queued for removal before the tracker looks;
only the saved bytes (without the equipment's modifiers) and the reload show. (b) The per-tick hash cycle (`touch_listed_tags`'s
`save_effects`) is shadowed: the zeroed UUIDs make the next tick's equipment sync remove the same attributes' modifiers anyway; the
run passes with the cycle disabled. It stays (faithful). (c) `ActiveTargetGoal.canStart` finds a player when the box grown by the
range intersects his box (about range + 0.6 along an axis), `shouldContinue` drops him when the Euclidean distance exceeds the range:
a range in between makes the target flap every goal tick. (d) `/tp` centres an argument without a decimal point (+0.5), also Y.

**Alternatives.** Refresh `nav.follow_range` wherever `follow_mods` change (rejected: many writers, the cache could go stale again).
