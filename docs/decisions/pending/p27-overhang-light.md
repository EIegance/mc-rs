## D-pending: client light after block-change packets (P27, floor under an overhang too bright)

**Symptom** (playtest 2026-10-17): a roof/box built while the Rust client was connected left the floor under it as bright as
outside (the original client: a gradient, dark at the back); other placed/broken blocks also failed to relight; a relog fixed
all of it (so the chunk-packet light and the mesher were right).

**Cause (proven by test)**: `net_client/chunks.rs::set_block` was a partial port of `ClientWorld.setBlockWithMetadataFromPacket`
-> `World.setBlockWithMetadata(.., 3)` -> `WorldChunk.setBlockWithMetadataAt`. It stored the block and moved the height map by
hand, but never ran `WorldChunk.updateHeightMap`: no `World.onHeightMapChanged`, no rewrite of the column's sky light
(0 from the old to the new height, then falling off below it) and no re-light of the 4 neighbour columns. It also ran
`checkLight` only if four cells 16 blocks away were loaded, inside `catch_unwind`, and skipped it when the block was
unchanged (vanilla: always). A single `checkLight` at the roof block cannot darken a column below it (the darkening BFS only
follows cells whose level is exactly the expected one), so the 15 from the packet stayed.

**Fix**: `set_block` now ports `setBlockWithMetadataAt` for `isMultiplayer` (no `beforeRemoved`/`onRemoved`/`onAdded`):
`precipitationHeight` reset at `y >= h - 1`, new section -> `populateHeightMap`, else `updateHeightMap` (mc-core's, made `pub`,
unchanged) at `y + 1` / `y`, `recheckGap`; then `World.checkLight` always (its own `isAreaLoaded(17)` guard replaces the
corner test; the `catch_unwind` is gone).

**No deferred sky-light work exists on the client**: `WorldChunk.tick` (`lightGaps`) is called only by `ServerWorld`
(ServerWorld.java:250); `ClientChunkCache.tick` returns false. What the client does per tick is `ClientWorld.tickChunks`:
`World.purgeTickingChunks` (the 15 x 15 ticking set, ambient cooldown, **one `checkLight` at a random cell within 5 of a
random player**, drawing `World.random`) and `tickAmbienceAndLight` for <= 10 ticking chunks not in `lastTickingChunks`, whose
only client work is `WorldChunk.checkBorderLight` (8 of 4096 columns per visit; `nextBorderLightCheck` is 4096 = done unless
`handleWorldChunk` resets it: partial updates, or any chunk outside the overworld; `handleWorldChunks`: outside the
overworld). Ported as `World::client_tick_chunks` (tick.rs), called in `Game` after the connection's tick, and the resets
in `apply_chunk` / `apply_chunks`.

**Approximations**: the order of the ticking set follows mc-core's simulated identity hashes (the JVM's are not
reproducible); it only orders the chunks of one round. The players list is the own player, then the other players by entity id
(vanilla: add order); it only affects which player the random check picks. Blocks with block entities removed by a packet
(`removeBlockEntity`) were not handled before and still are not.

**Evidence**: `chunks.rs` tests (GCP): a 5 x 4 roof gives 13/14 under it like the server (sky light, block light, height map
identical to `World::set_block_with_metadata` after every edit of a box, a torch, glowstone, a shaft, the roof opened); the
Nether border checks light a dark glowstone in ~10.4k ticks; the random check heals a wrong cell. Mutants:
`tests/mutants/p27_light.py` (22; the one that deletes the `client_tick_chunks` call in `Game` survives: that wiring needs a
window/GPU context). GPU scene to add: `overhang_floor`.
