## D-pending: NP4 item / vehicle / rider arms - 18 sites: 2 ported, 11 unreachable (D), 5 left (a crafted Riding compound only)

What: batch B4 of docs/NOT_PORTED_PLAN.md after the reachability audit. One probe (`ScenarioNpride`, variant `npride`, suite
`worldnpride`, 330 ticks: ten sealed 7 x 7 pens, one case per pen, started every 4 ticks, a second player) and one test
(`oracle_npride`, replayed by `tests/stage/npride.rs`): `npride: 10660 packets in 330 ticks identical`. Plus `tests/np4_unreachable.rs`
(mc-core), the audit of the item sites against the generated registry.

Ported (port + case in the probe):
- horse_ride.rs `horse_bond_tick`: a mob rider bucked off by the bond goal. `Entity.startRiding(null)` of a mob: deltas cleared, the rider
  put at (horse.x, horse.minY + horse.height, horse.z) with its own angles, the horse forgets it; the temper is rolled only for a player.
  Pens 0 (cow) and 1 (zombie) on a wild horse.
- horses.rs `horse_take_fall_damage`: `rider.takeDamage(FALL, n)` for a mob rider goes through `pathmob_take_damage_src` (the rider's own
  `takeDamage` chain: animal flee state, monster walk target). Pens 5, 6, 9 (zombie, cow, chicken on a horse 13 blocks up; the chicken dies).
- (exercised, no change needed) `rider_controls` with a mob rider (pens 2, 3, 4: zombie, cow, skeleton steer a tame saddled horse),
  `rider_take_fall_damage` of a pig's rider (pens 7, 8).

Unreachable, the panic stays with the reason in a code comment (one line of vanilla evidence each):
- boats.rs `boat_move_after`, vehicles.rs `minecart_move_after` / `minecart_tick`: the `HazardOp`s come from `check_block_collisions` (Cactus,
  Portal, EndPortal) and `move_tail_collide` (Fire); `Fizz` is made in mobs.rs alone.
- entity_nbt.rs `save_id`, vehicles.rs `minecart_interact`, `minecart_item_variant`: carts are made with variants 0, 1, 2, 3, 5 (the five
  minecart items, the chunk loader); `MinecartSpawner` (type 4) is kept as opaque NBT, never an `Entity::Minecart`.
- pig_ride.rs `player_control_tick`: `PlayerControlGoal.canStart` needs `rider instanceof PlayerEntity` (a cow and a zombie on a pig run in pens 7, 8).
- mining.rs `block_item_use_on` "placing item": every block below 256 (and every registered item below 256) is in `PLACEABLE_ITEMS`.
- interact.rs "using item": every item with a `startUsing` (food, bow, sword, armour, buckets, boat, potions, bottles, eggs, spawn egg, maps, rods,
  carrot on a stick, books: `openEditBookScreen` is empty on the server) is handled above the guard; the rest of the registry has none.
- commands/mod.rs `exec`: `run_command` looks the name up in the 41-name registry, which are the arms. handler.rs `handle_incoming`: the socket
  layer queues exactly `HANDLED_IDS`; 1, 2, 9, 252, 254 are answered in `netio`.

Left (precise panic message; only a crafted `Riding` compound of a spawner or a chunk reaches them - no vanilla play mounts it):
- vehicles.rs:121 / :248 / :328 (`vehicle_rider_position`, `mob_ride_tick`, `player_ride_tick`): a rider on a bat, item, arrow ... ;
  boats.rs `rider_take_fall_damage`: a rider that is not living; horse_ride.rs / horses.rs: a bat riding a horse. All would need the
  `Entity.updateRidden` of that kind. Vanilla's mounters: player -> rideable minecart / boat / pig / horse, a living non-player non-golem pusher ->
  rideable minecart, spider -> its skeleton, MobSpawner / AnvilChunkStorage `Riding`.

Found on the way (not this batch): the port's fall damage of an animal (`living_take_fall_damage` -> `living_take_damage`, the horse's too) skips
`AnimalEntity.takeDamage` (`inLove = 0`, `fastMovementCooldown = 60`, `walkTarget = null`): a cow in love that falls 4+ blocks keeps its love in
the port (suspected from the code, not probed).
Mutation (Oracle VM, `tests/mutants/np4.py`, killer `oracle_npride`): 6 of 8 killed. The two survivors reset `riding_pitch_delta` / `riding_yaw_delta` of the bucked-off mob: both are only read while riding and every mount resets them first (equivalent).
