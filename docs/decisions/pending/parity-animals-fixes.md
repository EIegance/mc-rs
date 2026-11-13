## D-pending: Parity fixes from the animals reading audit (name tag / lead on horses, love ends on any damage, calf follows mooshroom)

What: four rows of `parity-read-animals.md`, each with a probe, a golden (captured on gcp) and a differential test.
1. `HorseBaseEntity.interactMob` calls the held item's `interact(player, horse)` before the anger (wild horse) and before
   `putPlayerOnBack` (tame adult): `horse_interact` now runs `mob_item_interact` there, so a name tag names the horse.
   Probe `horsetag` (`ScenarioHorsetag`, `worldhorsetag`, test `oracle_horsetag`).
2. `HorseBaseEntity.isTameable` is `!isAngryHorse()` (type 3 / 4), not the rearing flag: `leash.rs` tests `htype`. Same probe:
   a rearing wild horse takes a lead, the zombie and skeleton horse refuse it (the skeleton horse is then mounted).
3. `AnimalEntity.takeDamage` ran only on the attacker paths. Now `living_take_damage` (no attacker) sets the existing
   `animal_fall_hit` flag (unless invulnerable) and the mob tick applies it right after `living_base_tick` (fire, lava, void,
   wall, drowning, poison, damage from outside the tick) as well as after the move (cactus, fall, as before): flee cooldown 60,
   no walk target, out of love. Probe `lovehurt` (`ScenarioLovehurt`, `worldlovehurt`, test `oracle_lovehurt`): burning, poison,
   cactus and a stone over the head each stop a fed cow breeding; the control pair breeds.
4. `FollowParentGoal.canStart` uses `getEntitiesOfType(childAnimal.getClass())` (`isAssignableFrom`): a calf also follows the
   nearest adult mooshroom. Probe `calfmoo` (`ScenarioCalfmoo`, `worldcalfmoo`, test `oracle_calfmoo`).

Why: playtest-visible differences found by reading the Java (name tags on horses are their main use).
Alternatives: applying the love reset through a `&mut PathMob` at every damage site (many signatures); the flag reuses the
fall's mechanism and the timing is exact for damage inside the tick (base tick before the AI, move before the love tick).
Evidence: each test fails on the code before the fix (horsetag tick 10 Random, calfmoo tick 12 yaw, lovehurt) and is
identical after. Probe note: a click on an entity reaches 6 blocks only with a clear line of sight (3 otherwise), so the
lovehurt pens are fences, not stone walls (the first capture fed nobody). The `d164` player-NBT check has no `Riding`: the
horsetag scenario dismounts before its end.
