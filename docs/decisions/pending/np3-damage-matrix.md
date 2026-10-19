## D-pending: NP3 damage matrix - 23 "who hurts what" sites: 4 ported, 16 unreachable (D), 3 left

What: the batch of docs/NOT_PORTED_PLAN.md section 5 (B1 + two B9 arrow sites). Reachability audit first (attacker x target from the
vanilla selectors and damage sources), then one multi-case probe (`ScenarioNpdmg`, variant `npdmg`, suite `worldnpdmg`, 380 ticks, a
stage over the shared stone floor, a second player) and one test (`oracle_npdmg`, replayed by `tests/stage/npdmg.rs`). The test is
identical: `npdmg: 11703 packets in 380 ticks identical`. A second probe, `ScenarioNpdmg2` (suite `worldnpdmg2`, test `oracle_npdmg2`),
puts 16 sealed pens of two mobs each through their own AI (an iron golem against a skeleton, creeper, spider, cave spider, witch, pigman,
silverfish, blaze, slime, magma cube, enderman, a bow skeleton and a wither; a snow golem against a blaze, a zombie, a skeleton): no port
change was needed, `npdmg2: 12825 packets in 300 ticks identical` (31 mobs, 19 left alive).

Ported (port + case in the probe, each branch run in the test):
- lightning.rs:303 a bolt on an ender crystal: `takeFireDamage(5)` -> `EnderCrystalEntity.takeDamage` explodes it (tick 332).
- projectiles.rs:989 an arrow hitting its own shooter in thorns armour (a player: ticks 124 / 170; a skeleton: 210 / 250): the thorns
  roll is made, the victim itself takes the thorns damage (`DamageSource.thorns(victim)`, scaled for a mob) and plays the sound.
- wither.rs:531 `magic_deal_damage` on a ghast's fireball (a shooterless skull hits a shooterless fireball, tick ~281):
  `ProjectileEntity.takeDamage(MAGIC)` = marked damaged, false.
- wither.rs:582 `WitherEntity.takeDamage` with an attacker that is not a `LivingEntity` (a shooterless arrow is its own attacker:
  ticks 30 / 55) and with a removed (ghost) undead attacker (a skeleton removed in the tick its arrow hits: refused, tick 62).

Unreachable, panic kept with the reason in a code comment (the evidence, one line each):
- combat.rs:524 callers are the zombie / skeleton / creeper melee goals and the old AI of pigman, enderman, blaze, spiders, silverfish.
- combat.rs:647 `tryDamage`'s target is a goal's attack target (player, villager, a living attacker) or the old AI's walk target =
  `getAttacker()`; the only non-living attackers (shooterless arrow / fireball) are removed in the tick they hit, so `walkTarget.isAlive()`
  is false before `targetInSight`. golems.rs:269 callers pass living targets or entities with a collision box (all covered).
- hazards.rs:70 the only unmapped `PlayerDamage` name is "thrown" (damage always 0, never recorded); :93 `next_fall_location` is only
  ladder / vines / water; :160 attacker ids are `LivingEntity` (player, mob, bat) or removed names.
- nether_mobs.rs:297 probe-only helper; :727 fireballs only find `hasCollision()` entities (items, orbs, arrows, throwables, bobbers,
  fireworks, eyes have none); :760 the attacker of a deflection is a player or a mob (or its ghost).
- ocelot.rs:137, :147 the ocelot's only target goal is `UntamedActiveTargetGoal(Chicken)`. old_ai.rs:130 the old AI kinds are exactly the
  matched ones (slime, ghast, squid have their own tick). projectiles.rs:959 only a player, a skeleton or nobody shoots an arrow.
- witch.rs:122 a witch targets players and living attackers (a bat does not attack). wither.rs:438, :449 only a wither shoots a skull and
  `ProjectileEntity.tick` removes a skull whose shooter is removed.

Left (precise panic message, own slice):
- golems.rs:310 a golem / wolf / zombie targeting the ender dragon itself: `EnderDragonEntity.takeDamage(source, amount)` is false (the
  arm is one line, `living_take_damage_from` already returns false for `l.dragon`); needs an End scenario (NP7).
- projectiles.rs:714 an arrow that crosses the thin box of an end portal block (119: it has a collision shape) in one tick sticks in it
  and changes dimension in the middle of its tick (the nether portal block 90 has no shape: never hit). NP7 (dimension tails).
- projectiles.rs:1012 thorns damage to an arrow's shooter that left the world: the removed object takes the damage (hurt sound, its Random,
  `Math.random()`), not ported.

Found on the way (not this batch): a wither wandering in a 5 x 5 chamber (first wander at tick 162 of an idle wither summoned at 12)
heads for another side in the port (yaw +30 vs -30; the random target is the same draw, the chosen position differs: light /
`getBlockPathWeight` of the chamber, or the pathfinder of a 0.9 x 4 mob). The probe removes the wither at 100. A flaming explosion
(a ghast fireball) draws from an unseeded Random: the probe removes the fireball before it hits anything.
Mutation (Oracle VM, `tests/mutants/np3.py`, killer `oracle_npdmg`): 18 of 20 killed. The two survivors change the `looting` / `living`
fields of the `Attacker` the skeleton's own thorns name (nothing reads them while the skeleton survives).
