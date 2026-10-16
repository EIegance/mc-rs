## D-pending: a spawn egg on a passive mob makes a baby (B1)

**What.** Right-clicking a passive mob with a spawn egg (item 383) on the server runs `PassiveEntity.interactMob`:
when `Entities.getType(egg metadata)` is assignable from the mob's class, `makeChild(this)` makes the child, which gets
`setBreedingAge(-24000)`, the parent's position with angles 0, is added, takes the egg's display name as its custom name,
and the egg is used up (not in creative; the slot cleared at zero). The method returns true for any spawn egg on a passive
mob, so a mismatched egg does nothing and skips the held item's `interact` (a pig's ride included). Covers pig, cow,
mooshroom (a cow egg: `MooshroomEntity extends CowEntity`), sheep, chicken, wolf, ocelot, villager, horse.

**Code.** `world/egg_baby.rs` (`passive_spawn_egg`, `egg_fits`, `is_passive`); `world/mobs.rs` `animal_make_child`
(the `makeChild` of `AnimalBreedGoal.breed`, now shared with the egg path; the breed path is unchanged in order);
`combat.rs` hook before the pig ride; `horses.rs` returns false for an egg (vanilla hands it to super); the bat's
assertion removed (`AmbientMobEntity.interactMob` is false, so a bat egg does nothing).

**Why.** Vanilla (reference `PassiveEntity.java` l.22-45, `HorseBaseEntity.interactMob` l.620, `VillagerEntity.interactMob`
l.148, `PigEntity.interactMob` l.104 which calls super first, `CowEntity`/`MooshroomEntity`/`SheepEntity`/`OcelotEntity`/
`WolfEntity` interactMob fall through to super for an egg). The old comment "a spawn egg on a mob does nothing" was true
only for non-passive mobs.

**Choices.**
- The parent is taken out of the map during `makeChild`; its Random draws are written back before the child is added.
  The child is added through `add_mob_then` so the tracker sees it unnamed (as `spawn_egg_entity` does).
- The parent is its own mate (`makeChild(this)`): a sheep's colour mixes the parent's dye with itself (the crafting
  grid, then the parent's Random only where the grid has no dye result).
- A villager's child runs `initialize(null)` (profession from `world.random`, the `Random spawn bonus` from the child's
  own Random), as `VillagerEntity.makeChild`.
- No hearts, no orb, no change to the parent's age or love (none of `breed()` after `makeChild`).

**Evidence.** Oracle `worldeggbaby` (ScenarioEggbaby, 80 ticks, two players, survival then creative): pig (two eggs,
stack to one then used up), named sheep egg ("Woolly"), cow egg on a mooshroom, villager, horse (foal, egg used up),
cow egg named "" on a cow; pig egg on cow, chicken egg on pig, bat egg on bat as negatives; creative three-pig-egg
stack kept. Test `oracle_eggbaby` compares every tick (estates, enbt, packets of both connections).

**Alternatives not taken.** Routing the egg through `animal_breed` with the parent's hearts suppressed: rejected, it
would share the post-makeChild ordering that vanilla does not have for the egg. A separate `makeChild` per species:
rejected, the breed path already had them.

**Open.** Zombie, creeper and the other non-passive mobs with a spawn egg: nothing happens (correct per vanilla), not
separately covered. A bat egg used on a block is the existing `spawn_eggs.rs` panic (65), unchanged.
