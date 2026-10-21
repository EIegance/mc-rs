## D-pending: pets, horses and spawners covered (COV3d)

**What.** One multi-case probe, `ScenarioCov3d` (variant `cov3d`, suite `worldcov3d`, test `oracle_cov3d`, 320 ticks, 14845 packets
identical), built on the stage harness (new record `cdmob i:tick i:kind <NbtIo>` in `tests/stage/cov3d.rs`: a wolf / horse made from the
edited NBT of a temporary mob; spawners come in as `benbt`). Cases: 9 tame hurt wolves fed pork, beef, chicken, rotten flesh (survival:
`wolf_interact` heal + stack), bread (the owner's click stands the wolf) and dye (collar, then the same colour); 3 wild wolves tamed with
bones, then stood up and fed pork at full health (love); a tame wolf in a sealed cell 14 blocks off (`FollowOwnerGoal` finds no path and
teleports it next to the owner); rain 40..110, so the wolves get wet and later shake (`wolf_tick_tail`, 48 ticks); a wild horse given horse
armour (angry sound); a tame saddled horse ridden into a 12 deep pit (`horse_take_fall_damage`: the rider is hurt too, 3 health); spawners
of Silverfish, Witch, Enderman, Blaze, LavaSlime, Slime, Ghast, Squid (in a sealed pool), Ozelot, 2x EntityHorse (donkeys appear in
`initialize`), Wolf with `SpawnData`, EnderDragon (a hall of 23 x 14 x 23) and of a name no entity has ("Zzzz").

**Ports fixed (the probe found them).**
- `entity_nbt.rs`: a wolf read from NBT with an `Owner` is `setTamed(true)`: its maxHealth base becomes 20 after the tag's attributes (the
  port left 8; the tag of a wolf the test made from an untamed temporary wolf differed).
- `ocelot_initialize` of a spawn egg / spawner ocelot (`initialize` runs before `addEntity`): the ocelot's constructor id and Random seed are
  taken first, the kittens' after them (`World::ocelot_pending`, the spider-jockey pattern); the port gave the kittens the lower ids.
- `mob_spawner.rs`: a name no entity has (or an abstract one) returns after `createSilently` with nothing drawn and the delay kept (the
  port panicked); names that exist but have no `MobKind` (Item, Arrow, minecarts, Giant, Bat, SnowMan, VillagerGolem, WitherBoss ...) still
  panic. A failed attempt of an ender dragon takes 8 ids and seeds (its seven parts).
- `spawner.rs mob_can_spawn`: `EnderDragon` (a `MobEntity`), `Villager` and the golems (`PathFinderMobEntity` with favour 0.0) use
  `MobEntity.canSpawn`, not the animals' grass-and-light rule they fell into.

**Unreachable (one line each).** `horses.rs` `cooldown` tick: the field is never set (public, no writer in the whole jar). The `ty 3 / 4`
branch of `horse_initialize`: `initialize` only makes type 0 or 1 (the group data holds nothing else); zombie / skeleton horses come from NBT.

**Not done.** A wolf puppy did not appear in 320 ticks (the pair was in love, the breed goal did not finish); no new coverage measurement
(the AWS disk was at 90 %): the lines above are shown by the test's own assertions (shaking, bones, love, teleport, donkey, dragon, fall
damage, the rearing horse). Spawners of the golems / wither / bat stay `not ported`.
