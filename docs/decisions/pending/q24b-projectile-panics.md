## D-pending: Q24b - the other projectile-damage panics (shooterless skull, deflected fireball, gone thrower, bats, vehicles)

**What.** Server-crashing "not ported" paths of projectile impacts, ported and proven by `oracle_projhit` (ScenarioProjhit, 310 ticks, two
players) and `oracle_projgone` (ScenarioProjgone, a witch):
1. A wither skull with no shooter (`shooter` is not saved, so a skull in flight over a chunk unload loses it): `hit.takeDamage(DamageSource.MAGIC, 5)`
   (`World::magic_deal_damage`: player, mob chain with no attacker, bat, crystal, vehicles, hanging, falling block / TNT), then the wither effect by
   difficulty, the blast. (A skull whose shooter was removed vanishes in `ProjectileEntity.tick`; the probe shows it: no hit.)
2. A ghast fireball a player deflected (punch, snowball / egg / pearl, arrow: `ProjectileEntity.takeDamage` -> the attacker becomes the shooter, motion =
   its look vector) hitting a player: `PlayerDamage::Fireball { player }` makes the blow a player's (pvp refused, hit timer, attacking player, kill score);
   a gone shooter that was a player stays a player (`player_names`; unreachable for a fireball: it vanishes with its shooter).
3. A fireball / skull against a bat, falling block, primed TNT, minecart, boat, hanging entity (`fireball_damage_entity`), same `takeDamage` as the arrow's.
4. **A large fireball hit by an arrow or a thrown snowball / egg / pearl / bobber** hit `unreachable!("an entity without collision")`: classic survival
   play (shoot / snowball a ghast's fireball back) crashed the server. Now `ProjectileEntity.takeDamage` (a dispenser's arrow is its own attacker: damaged,
   true, no deflection; a dispenser's throwable has none: damaged, false).
5. A splash potion whose thrower is gone (a witch killed while its potion flies) used the thrower object's last position (ghost); a splash potion on a bat
   (effects, harming / healing).
6. `probe_projectile(kind >= 2, None)` sizes the box before placing it (the server's skull has no x/y/z constructor: `new WitherSkullEntity(world)` by hand).

**Why.** Each was a live-server panic reachable in survival. **Alternatives.** None: bug-for-bug.

**Evidence.** projhit: skulls on a player / pigs on normal and hard (wither 10 s / 40 s), a skull from a removed pig (it vanishes), four punched fireballs (a pig, the second
player, the second player with pvp off: refused, killing the second player), a snowball and an arrow deflecting a fireball into a pig, fireballs / skull on a boat, a minecart and two bats, splash
potions (poison, harming, healing) on bats; every packet of both connections and every `estate` / `enbt` identical. projgone: the harming potion of a killed witch.

**Probe notes.** A ray starting inside a bat's box does not hit it (the bats are shot at from outside, fast); a minecart placed at `py` sinks into the glass floor
(its constructor places the box at `y - 0.35`): placed at `py + 0.35`.

**Not ported (left, listed).** Arrow stuck in a nether / end portal block (`projectiles.rs`: `onEntityCollision`), an arrow hitting its own shooter in thorns
armour, thorns damage to a shooter that is no player or mob, a bobber hooked to a dragon part whose dragon is gone, a creative player's splash potion,
custom potion effects, a primed TNT / falling block / hanging entity as a fireball target (code ported like the arrow's, no oracle scenario), an ender pearl
whose player thrower quit or respawned (`ender_pearl_land`: `networkHandler.disconnected` / dead-player semantics need a quit scenario).
