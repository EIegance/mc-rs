## D-pending: B4b - the open items of the extreme portal soak

**Status.** Done: items 1-5 below, each with an oracle passing every tick; regression 695 passed 0 failed, CLIPPY OK, mutants run. Left: item 6 (maps of two players in different dimensions).

**What / why (cause -> fix).**
1. `b4mp2crowd` (pushes of the tenth arrival): `Entity.changeDimension(1)` returns into the middle of the entity's `move` (called from `checkBlockCollisions`)
   with `Entity.world` the destination, so the REST of the tick runs there. The port ran it in the source world and dropped it. Now
   `World::end_portal_tail` (mc-core `world/dimension.rs`) runs in the destination after the copy is added: the cells of the block-collision loop after the
   portal cell (`EntityBase.portal_rest`, read from the destination, which may generate a chunk), the rest of `Entity.move` (`isInWaterOrRain`,
   fire source: panics if it meets fire), a mob's `collideWithNearbyEntities`, a minecart's / boat's rest of `tick` (`minecart_tick_rest`,
   `boat_tick_rest`), a bobber's rest. The source skips its own pushes (`pending_dimension`). `setPositionAndAngles` also resets the previous position and
   angles (`lastX`, `lastYaw`): a cart's yaw is not turned by the jump (this was the last cause of the crowd's difference: a dead cart's yaw gate).
2. `b4endout2`: the same tail: the loop's remaining cells are read from the overworld (its chunk at the old x, z is generated: 4 x 289 `World.random` draws
   of the structure scan).
3. `Riding`: `Entity.readNbt` ignores the compound, so `read_entity` no longer panics; the chunk save writes `writeNbtIfNotMount` + the `Riding` chain
   (`write_entity_for_chunk`), the chunk load (`reload_saved_chunk`) makes the vehicles down the chain and mounts them (ids are the final ones).
   Found with it: `LivingEntity.baseTick` makes a rider with its head under water get off a living mount (`startRiding(null)`). Oracle `b4ride`
   (riders through a chunk unload / reload, a cart with a rider through a nether portal).
4. Bobber on an end portal block: no copy (no registry key), `remove()` clears the thrower, tail as above, from the End no surface height is read. Oracles
   `b4bobber` (overworld -> End, End has nobody), `b4bobber2` (End -> overworld on a chunk border).
5. Respawn of a dead player: `removeEntityNow` -> `PlayerEntity.remove()` drops the cursor stack and the crafting grid where the body lies (oracle
   `b4qdead2`, death in the Nether). Not done: the same for the End exit (`leave_the_end` should close the menus at once, `respawn(alive)` again).

**Not ported / open.** Maps of two players in different dimensions (holder removal across worlds: the port keeps `maps` per `World`); items, orbs, thrown
entities, arrows, fireworks and falling blocks only get the loop's remaining cells and no move-tail in the destination (mobs, carts, boats, bobbers do);
a tail that meets fire / a burning wet entity / a cactus panics.

**Alternatives.** Running the transfer inline in the middle of the tick (rejected: the tick runs on a clone with the world borrowed).

**Mutants** (`tests/mutants/b4b_portal_open.py`, oracle VM, 6 tests): 14, 10 killed. Survivors: cart `last_yaw/last_pitch` reset (the 170-degree flip gate is never near),
boat `last_x/y/z` reset (no boat crosses in the tests), the source's push skip `pending_dimension.is_none()` (no neighbour in the source world), the thrower
clear of the bobber (the thrower's `fishHook` is not observed; its next bobber sets it anyway).
