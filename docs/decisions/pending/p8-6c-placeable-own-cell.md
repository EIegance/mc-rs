## D-pending: P8-6c - the server counts the placer's own box for `PlaceableItem`, `SlabItem`'s merge and the snow layer; the fire "vy" difference was the harness

**What.** P8-6b's harness found the Rust SERVER placing cake, repeater, comparator, flower pot, cauldron and brewing stand into the
cell the placing player stands in. Vanilla: `PlaceableItem.useOn` calls `world.canPlace(block, x, y, z, false, face, null, stack)` - entity
NULL, so `isUnobstructed(box, null)` ignores nobody and the player (`LivingEntity.blocksBuilding`) refuses. (`BlockItem.useOn` passes
`player` and so ignores it: P8-6 item 3, unchanged.) The Rust server takes the player out of the entity map while its packet is handled
(`with_player`), so nothing counted it. `World::block_item_use_on` (the server entry) now passes the placer's box as `all` to
`block_item_use_on_among` (the client already did): it is counted by `PlaceableItem` (all six + sugar cane / string, whose box is null or
unreachable), by `SlabItem`'s merge (`isUnobstructed(double slab box)`) and by the snow layer's merge - the same entity-less
`isUnobstructed(box)` in vanilla, so those two had the same hole (a slab merged into / snow stacked in the player's own cell).

**Fire / flint and steel `vy` 2.5e-5 every tenth tick: not the server, not the prediction; two harness artefacts.**
1. The port script went to the fire 20 ticks after login: the integrated server's spawn protection (60 ticks, `player_take_damage` returns
   false) swallowed the first hurts, so the hurt cycle (every 10 ticks, the invulnerability window) started 15 ticks late. The original's trace
   starts 100 ticks into the world. `port_script` now waits 60 ticks first.
2. `ClientWorld.tick` runs `networkHandler.tick()` (the packets) AFTER `world.tickEntities()`, and `SceneShot`'s trace line comes after the
   whole `Minecraft.tick`: the velocity packet of a hurt (`markDamaged` -> EntityVelocity, `-627 / 8000 = -0.078375`) is in the original's
   line of that tick. The port applies the packets at the start of the next step, before its tick (equal physics, one observation point
   later). `p86_trace_line`'s sibling `[p86v]` logs the own-entity velocity packet; `parse_port` shows it in the line before. With both,
   `flint` and `firecharge` are 0 differences.

**Evidence.** Oracle `worldnpplace` (`ScenarioNpplace`, `oracle_npplace`): 70 ticks, the six items into the feet cell (refused), next to the
player (placed), onto a snow layer in the feet cell, water in the feet cell; a slab onto a slab and snow onto 4 layers in the feet cell
(refused), a slab merge next to the player (merged). Without the fix: tick 4 differs (a block change + a sound the original does not send). With
it: identical. Harness `check_p8_6b_useon.py`: the 8 `known=` marks are gone, every case identical (see the commit message for the run).

**Alternatives.** Keeping the player in the entity map during `block_item_use_on` (it is taken out on purpose; other code ignores it by
id). Moving the packet application in the client behind the tick (the physics is the same; only the trace point differs).
