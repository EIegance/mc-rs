## D-pending: B4c - the portal leftovers (the move tail of non-living entities, maps of two dimensions, an anvil on a helmet)

**Status.** Done: items 1 (non-living kinds), 2 and 3, each with an oracle passing every tick (`b4tail`, `b4tail2`, `b4cmap`, `anvilhelm`). Left: the fire step of
a MOB / cart / boat / bobber in the destination of an end portal (still a panic, below).

**What / why (cause -> fix).**
1. `Entity.changeDimension(1)` returns into the middle of `Entity.move` with the destination as `Entity.world`, so the REST of the entity's tick runs
   there, on the old object (flagged removed, listed in the destination until its removal pass). B4b ported that for mobs / carts / boats / bobbers; items,
   orbs, rockets, falling blocks and primed TNT only got the loop's remaining cells. `World::end_portal_tail` (mc-core `world/dimension.rs`) now runs, in the
   destination: the remaining cells, the fire step (`end_portal_move_fire`: a fire source costs a `Fire` op, a burning entity in water / rain fizzes) and the
   kind's own rest of tick, split out of the ticks so both call the same code: `item_tick_rest` (the 25th-tick / block-change branch: the lava bounce, the
   friction), `orb_tick_rest`, `falling_tick_rest` (fallingTicks == 1: `getBlock != block` removes it / `removeBlock`; the landing places the block in the
   destination), `tnt_tick_rest` (a fuse of 0 explodes THERE), `firework_move_after` (the launch sound; before this the End -> overworld rocket did not get it).
   An arrow's `checkBlockCollisions` is the last thing it does: the cells are all of its tail. Fire in the tail no longer panics for these kinds.
   Found on the way: the falling block / TNT / rocket took the fizz and the anvil's fall damage after the portal check (and the anvil's, `takeFallDamage`
   inside `move`, never at all when it crossed): the fall damage now comes first, the fizz only when the entity stays.
2. Maps: `Net::swap_to` already carries the maps (and the id counter) to the world in the slot, so `map_N.dat` is saved once from `server.world.maps`. What was
   missing is that a map's holder is the player OBJECT, wherever it is: `SavedMapData.tickHolder` walks `holders` and keeps a holder whose player is in
   another dimension (`!removed && inventory.contains(item)`), the port looked the holder up in the ticking world's entity map and dropped it. The server now
   keeps `World::foreign_map_players` (the players of other dimensions, cloned at the start of each world's tick while a map exists; `refresh_foreign_throwers`)
   and `map_player` finds a holder by (entity id in its world, network id). Oracle `b4cmap` (two players with map_0, crossing in the same tick).
3. Anvil / falling block on a helmet: `LivingEntity.takeDamage` wears `getEquipment(4)` with `takeDamageAndBreak((int)(amount * 4.0F + nextFloat() * amount * 2.0F))`
   (the holder's Random, before the invulnerability timer: an ignored blow still wears it) and the blow is `amount * 0.75F`. `DamageFlags.block` carries the source
   for the mobs, `PlayerDamage::Anvil / FallingBlock` for the player; `mob_wear_piece` is `thorns_wear_mob`'s body. Oracle `anvilhelm` (ten kinds with
   different helmets - new, nearly broken, Unbreaking, a pumpkin - and the player, two anvils each).

**Not ported / open.** The fire step in the destination of a MOB, cart, boat or bobber (`end_portal_move_tail` panics: the old mob would take `takeFireDamage`
there - a hurt sound, a death with drops in the destination); a rain-wet burning item (the fizz of the tail) is ported but no oracle has rain at the destination;
a cactus / fire BLOCK cell in the remaining cells of a mob / cart / boat (panic); `Thrown` entities have no `checkBlockCollisions` (never reach the tail).

**Alternatives.** Running the tail inline in the source tick (rejected, as in B4b: the tick runs on a clone with the world borrowed); a second player is the
observer of the destination (sounds, blocks) because the old object's own state is lost with it.

**Evidence.** `anvilhelm`, `b4tail` (Nether -> End, observer on the platform), `b4tail2` (End -> overworld, observer in a room 8 blocks from the lava cage
and the rocket), `b4cmap` all identical; without the fixes `b4cmap` differs at tick 10 (the map packet) and `b4tail` / `b4tail2` at the explosion's `World.random`.

**Mutants** (`tests/mutants/b4c_portal_leftovers.py`, oracle VM, 4 tests): 17, 12 killed. Survivors: the player's `FallingBlock` source (only an anvil hurts entities
without NBT, so equivalent), `orb_tick_rest` (the friction read of a chunk already generated), the fire step's `Fire` op and fizz for non-living kinds (the old object's
damage is lost with it; the fizz needs rain at the destination), the network-id check of a holder in the same world (ids collide only across worlds).
Test geometry notes: an item inside a portal block is pushed out of it (`noClip`) and never touches it, so `b4tail2` drops it from above, at rest; the
overworld's rooms are set after the observer's chunks are loaded (a `put` into an unloaded chunk of another dimension did not persist in either run).
