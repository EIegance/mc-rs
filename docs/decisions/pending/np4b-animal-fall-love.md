## D-pending: an animal's fall damage resets its love (AnimalEntity.takeDamage)

**What.** `AnimalEntity.takeDamage` runs before `LivingEntity.takeDamage`: after the invulnerability check it sets
`fastMovementCooldown = 60`, (`aiEnabled` false: the flee speed modifier), `walkTarget = null` and `inLoveTimer = 0`.
A fall that hurts goes through it (`LivingEntity.takeFallDamage` -> `this.takeDamage(FALL, ceil(d - 3))`), so a loved cow,
pig, sheep, wolf, ocelot, mooshroom or horse that falls loses its love. A chicken's `takeFallDamage` is empty: no damage,
no reset. The port's fall path called `living_take_damage` directly and skipped the reset.

**Fix.** `LivingBase.animal_fall_hit` is set by `living_take_fall_damage` (and `horse_take_fall_damage`) when the damage is
not refused by invulnerability. `World::animal_fall_reset` applies the reset: after the animal's move (the tick's `living_mob_tick`
call), and for a rider that is an animal right after the vehicle's fall (`boats.rs`). The flag is taken (cleared) in both
places. The love tick comes after the move in the port too, so it sees 0, as in vanilla (no hearts drawn that tick).

**Evidence.** `oracle/suites/worldnpfall.json` (ScenarioNpfall, 30 trials: cow, pig, sheep, chicken, wolf; loved or not;
falls of 4, 6, 10 blocks into a pit; 728 ticks, both the packets and every entity's estate). Before the fix the first
difference was tick 16, a cow that landed from 4 blocks: the golden's Random had no heart draws (the reset came first),
the port drew them. After the fix `oracle_npfall` passes.

**Alternatives.** (a) Pass the PathMob's love state into `living_take_fall_damage`: needs the animal fields threaded through
every caller of the move (ai, boats, leash); rejected. (b) Reset in the love tick from a "fell this tick" flag: the decrement
would run first and could draw a heart at 600 % 10; rejected in favour of the same-point reset.

**Not ported (open).** `AnimalEntity.takeDamage`'s `!aiEnabled` branch (the fleeing movement-speed modifier for NoAI animals)
is not in the port's attack path either (`combat.rs` sets only `fast_movement_cooldown`, `in_love`, and wolves' walk
target); the fall path does the same. Not probed (no NoAI animal in the scenario). Also: the attack path clears the walk
target only for wolves, while vanilla clears it for every animal; the fall path does it for all animals.
