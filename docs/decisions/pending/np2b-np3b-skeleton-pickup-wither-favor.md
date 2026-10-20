## D-pending: NP2b skeleton loot pickup runs updateAttackType; NP3b the wither wanders by monster favor

**NP2b.** `MobEntity.mobTick`'s loot pickup ends in `setEquipment(slot, item)`; a skeleton's override runs `updateAttackType` for
slot 0 (`removeGoal` of the melee and the range goal, then `addGoal(4, ...)` for the item in hand). The port wrote
`l.equipment[slot]` directly (monsters.rs `mob_loot_pickup`), so a skeleton that picked up a sword kept its bow goal (and the reverse).
Fix: `World::skeleton_update_attack_type(goals, nav, hand)` (mobs.rs), used by `mob_set_equipment` and by the pickup. It also handles an
ACTIVE attack goal, which the old `mob_set_equipment` asserted away: `GoalSelector.removeGoal` stops it first (melee: path cleared;
projectile: target, seen ticks, cooldown reset), drops it from the active list, and the active indices follow the removals.
`mob_loot_pickup` now takes the `PathMob`. Probe `nploot` (`ScenarioNploot`, suite `worldnploot`, `oracle_nploot`, 300 ticks): four sealed
pens (zombie, zombie with a pumpkin, skeleton with a bow, skeleton with empty hands) given armour of each tier, swords (ties by damage
value and by a tag), a pumpkin, a stick, a bow; two open skeletons that see the player and take a sword / a bow while their attack goal runs.
Without the fix the test fails at tick 41 (the skeleton's yaw and velocity). New stage records `nlmob`, `nldrop` (`tests/stage/nploot.rs`).

**NP3b.** The idle wither's first wander differed from the original (first difference at tick 136 of the chamber, a different path end).
Cause: `Goal::WanderAround`'s `getPathfindingFavor` chose the animal's (`grass ? 10 : brightness - 0.5`) for the wither, because the
monster set was matched on the loot kind (zombie, skeleton, creeper, witch) and the wither has none of them. `WitherEntity extends
MonsterEntity`: `0.5F - brightness`. Fix: `|| ax.kind == MobKind::Wither`. Probe `npwither` (`ScenarioNpwither`, suite `worldnpwither`,
`oracle_npwither`): a wither alone in a 5 x 5 x 8 chamber for 400 ticks. The pathfinder was not at fault (the earlier guess).

Alternatives: none for NP3b. For NP2b a fix in the goal selector itself was not needed (indices kept by hand: only these two goals are
ever removed).
