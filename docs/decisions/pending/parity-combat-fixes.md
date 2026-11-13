## D-pending: parity combat fixes (last attacked mob, doMobLoot XP, fire charge vs wolf, rider vs horse, wolf bite on a player)

What (all with every extension off, vanilla 1.6.4 as the oracle):
- `LivingEntity.setLastAttackedMob(entity)` stores only a `LivingEntity` (null otherwise, the time is still set). The port stored
  the id of a boat, minecart, fireball, crystal or dragon part; the owner's tamed wolf (`OwnerHurtGoal`) then panicked at
  `targets.rs` ("an alive target has a body"). Fixed in `combat.rs` (3 sites), `nether_mobs.rs`, `the_end.rs`, `dragon.rs`.
  Test: `crates/mc-server/tests/owner_hurt_nonliving.rs` (boat, minecart, fireball next to a tamed wolf; no panic in 40 ticks).
  No other consumer of the revenge or last-attacked target assumes a living body: `setAttacker` is gated by `living`.
- `LivingEntity.tickPostDeath` needs `doMobLoot` for the XP a dead player drops (`hazards.rs player_death_xp`). Probe
  `ScenarioDoloot` (4 deaths, rule true / false / true / false, 10 levels each), test `oracle_doloot`.
- `WolfEntity.takeDamage` halves for an attacker that is neither a player nor an `ArrowEntity`: a shooterless fireball (a dispenser's
  fire charge) is its own attacker and halves (3 instead of 5). `mobs.rs`. Probe `ScenarioFirewolf`, test `oracle_firewolf`.
- `HorseBaseEntity.takeDamage`: `rider.equals(attacker) ? false : super.takeDamage`: the rider's blow no longer resets the horse's
  love and flee cooldown (`combat.rs`). Fixed from the source only (no golden: a ridden, in-love horse needs a long setup).
- `LivingEntity.takeDamage` for a player victim: a tamed wolf's bite sets `playerHitTimer = 100`, `attackingPlayer = null`
  (`mining.rs`). From the source only (visible only in the kill credit of a later death).

Refuted: audit row 4 (painting / frame punch). `DecorationEntity.onPunched` returns `takeDamage(player, 0)` = true, so
`PlayerEntity.attack` ends there: no sprint stop, no fatigue, no damage gate. The Rust shortcut is right (only an invulnerable
frame would fall through to the full attack; not reached in play).

Left: audit row 5 (NBT `Invulnerable` mobs are hurt in Rust; Java `isInvulnerable()` gate in `LivingEntity.takeDamage`), low impact.

Alternatives: none for the crash (Java semantics are explicit). Evidence: goldens `worlddoloot` and `worldfirewolf` are deterministic
(sha256 08c734ee..., 07e8689e...), the tests are differential against them.
