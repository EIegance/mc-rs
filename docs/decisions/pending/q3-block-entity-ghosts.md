## D-pending: Q3 + Q4 - block-entity ghosts and the chest lid on the client of a server game

**What.** Playtest 3 (two testers, Rust client on a server): a broken chest comes back when any block is placed in its cell; a broken
ender chest, enchanting table book and end portal stay drawn; grids of chests / trapped chests show ghost halves; no lid animation.

**Causes (one per item).**
1. Chest / trapped chest / 2. ender chest / 4. enchanting table / 5. end portal: `net_client::chunks::set_block_in_chunk` (packets 52 / 53)
   stored the block and never touched the chunk's block entities. Vanilla's `WorldChunk.setBlockWithMetadataAt` on a client
   (`isMultiplayer`) removes the old block's entity when `old != new` and the old block is a `BlockEntityProvider`
   (`World.removeBlockEntity`: `getBlockEntity` first, then `removeBlockEntityAt` -> `markRemoved`), then, for a new provider block, makes
   the entity if missing and calls `clearBlockCache()`. The entity stayed in the chunk map, and the renderer / book tick / `be_list` read
   the map; glass "brought it back" only because a later pass (compile, chest model draw) saw the entity at a cell with a block.
3. Ghost chest halves: the renderer paired chests by comparing block ids every frame instead of reading what the entity found
   (`updateShape` -> `northNeighbor` ... with `doubleChest` / `clearBlockCache` / `combineWithNeighbor`), and a removed chest never told its
   neighbours (`markRemoved` -> `updateShape` once more) - the server port's `chest_removed` reused the neighbours stored earlier, so a chest
   that never looked (not ticked / rendered yet) told nobody. Now `chest_mark_removed` redoes the lookup with the chest's cached kind
   (`getChestType()`: read from the block on first use, 0 for anything but a chest) and tells each same-kind neighbour; `ChestBlockEntity`
   keeps `chest_type` (-1 until asked). The renderer calls `updateShape` per chest in its loop's order (`update_chest_shapes`) and reads the
   neighbours the entity holds; a scene (no `World`) falls back to the block ids, which is what a fresh entity's first `updateShape` finds.
4. Lid: the client never ticked block entities except pistons. `World.client_tick_list` ticks chests (`updateShape`, lid, the pitch draws;
   no recount of viewers: `!isMultiplayer`), ender chests (no queued event: `addBlockEvent` on a client runs `doEvent` at once) and beacons
   (the pyramid every 80 ticks; no effects). Block event 54 reaches whichever entity is at the place (`BlockWithBlockEntity.doEvent`),
   now also for 130. The lid sounds are `World.playSound` (silent on a client; only the server's packet 62 is heard): draws kept, event dropped.
Also (found on the way, same area): packets 130 (sign text, `Unable to locate sign` chat line) and 132 (spawner / command / beacon / skull
`readNbt`) were not handled; a full chunk packet over a loaded chunk is a new `WorldChunk` (entities gone); `WorldChunk.update` clears
every entity's block cache; the renderer lists only entities of blocks that have one (`updateRenderer`'s `isBlockContainer` test).

**Alternatives.** Keep block-id pairing in the renderer and only fix removal (rejected: the ghost halves are the cache's quirks, vanilla's
and not reproducible without the entity state). A per-frame sweep dropping entities without a block (rejected: hides the cause).

**Evidence.** Client tests `net_client::block_entity_tests` (removal for chest / trapped / ender / table / portal / sign / skull / beacon /
spawner / note; packets 52 and 53; replacement by the other kind; pairing grid; break-one-of-a-pair; lid per tick after event 54, closing,
draws, no sound, no recount; ender chest; beacon; sign / skull / beacon / spawner packets; full and partial chunk packets). Screens
`chest_grid` (12 pairs of both kinds along x and z, two ender chests) and `chest_open` (`chestlid=4:1`, partial 0.5) 0.000 % against the
original; `SceneShot.java` gained `chestlid` and `chestdump` (writes `chests.txt`: the original's neighbours / cached metadata per chest).
Note for scenes: overlapping rotated doubles (facing 5 paired along x) z-fight in an order the original takes from a `HashSet` of entity
identity hashes, so the scene keeps pairs along their facing.
Regression (GCP, `-p client -p mc-server -p mc-core --no-doc`): 1001 passed, 1 failed - `a_published_game_takes_a_second_player_over_the_network`
read a block next to a chunk that had not arrived in a test client world without `empty_for_missing` (the login's worlds have it): the test
now builds its worlds like `client_world`; `-k net_client` then 120 passed, 0 failed. Clippy CLIPPY OK (default + perf layer). Mutants
`tests/mutants/q3_block_entities.py`: 18 of 18 killed (`remote.py mutate -n 1 --vm gcp -- --testpar "-p client -k block_entity_tests"`; both VMs
were short of disk for -n 2).
Not ported (rows for NOT_PORTED.md): the old `WorldChunk`'s entities that keep ticking after a full chunk packet replaced it; `setBlockEntityAt`
marking a replaced chest removed; the spawner's `displayEntity = null` on packet 132; the client ticks of furnaces / brewing stands / hoppers
/ note blocks (nothing is drawn from them); the render list's delay until the section is recompiled.

