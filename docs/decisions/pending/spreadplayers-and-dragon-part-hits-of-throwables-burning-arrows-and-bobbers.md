## D-pending: /spreadplayers, and throwables, burning arrows and fishing bobbers hitting ender dragon parts

- **What:** `commands/spread.rs` ports `SpreadPlayersCommand` (arguments, the players list with duplicates and selectors, one pile per
  player or per team, the 10000-round push loop, the liquid / fire / empty-column check, the teleports through
  `handler_teleport`, every message, `String.format("%.2f")` as Java's `FormattedFloatingDecimal` does it: the digits of
  `Double.toString` rounded half up, 1.005 is "1.01"). `projectiles.rs`: a throwable meeting a dragon part (the part's box is
  its own, `part_shape`); `thrown_damage_entity` of a part is `EnderDragonEntity.takeDamage(part, source, 0)`: always true, the dragon
  turns, and only a player thrower (`getAttacker() instanceof PlayerEntity`) goes on to `damageDragon` (body parts: 0/4 + 1 = 1);
  a potion and an experience bottle never call `takeDamage`; a splash potion's `getEntitiesOfType(LivingEntity)` has no parts (they
  are no entities of the chunk lists) but reaches the dragon itself. A burning arrow: `setOnFireFor(5)` on the part (the dragon ticks its
  parts: the fire hurts the part every 20 ticks and turns the dragon). A fishing bobber: `takeDamage` is true, so the part is the
  `hookedEntity`; the part is never `removed`, the bobber follows `part.x`, `part.minY + height * 0.8`, `part.z`; reeling in pulls
  the part (nothing observable) and wears the rod by 3. A hooked part whose dragon is gone panics (not ported).
- **The unseeded `new Random()` of the command:** pinned like D69's entity Randoms, in `oracle/java/boot/java/util/Random.java`: a
  `new Random()` made by the class named in the system property `oracle.spreadClass` takes the seed of `oracle.spreadSeed`
  (the probe sets both, the seed per run, recorded as `spreadseed i:tick l:seed`). The port takes the seeds from
  `Net::spread_seeds` (first in, first out) and the clock when none is left (a live server).
- **Why not more pinning:** the command's Random is a local of one method; no field to reseed afterwards, and a per-run seed
  keeps the pond / failure scenarios reproducible.
- **Evidence:** `oracle_spread` (worldspread: 17 runs: the seven argument errors, one player, selector, teams red / blue / same / one
  team and none, duplicates, a pond that makes piles start over, a spread the range cannot hold, a failure with ten piles; every packet,
  the player's state and the entities identical for 112 ticks), `oracle_dragonhits` (worlddragonhits: 270 ticks in the End: snowballs,
  eggs, splash potions of speed / poison / health / harming, experience bottles, burning arrows against all seven parts, thrown by the
  player and by nobody; two ender pearls over the body; three bobbers, two reeled in).
- **Probe detail:** the pearl teleports the player over the platform; the server puts it back (`ptp`) a few ticks later, a standing
  client would float and be kicked.
- **Not ported / open:** `/spreadplayers` over players of several dimensions panics; `debug` and `publish` still say "not ported".
