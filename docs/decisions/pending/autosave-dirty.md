## D-pending: the autosave writes the chunks vanilla's `shouldSave` picks (AUTOSAVE-DIRTY, a parity fix)

**What.** `World::queue_all_chunks` (the 900-tick autosave and the shutdown / `save-all` save) built the NBT of EVERY loaded chunk on the tick
thread. Vanilla's `MinecraftServer.saveWorlds` -> `ServerWorld.save(true, null)` -> `ServerChunkCache.save(true, ..)` writes a chunk only when
`WorldChunk.shouldSave(true)`: `dirty || (lastSaveHadEntities && world.getTime() != lastSaveTime)`. `saveChunk` then sets `lastSaveTime`,
`writeChunkToNbt` sets `lastSaveHadEntities` (an entity was written), the loop clears `dirty`. The 24-chunk cap is for `save(false)`, which
nothing calls (autosave, shutdown and `/save-all` all pass `saveEntities` true: one rule). A chunk unload still always saves.

**Port.** `Chunk::{dirty, last_save_had_entities, last_save_time}` + `should_save` / `saved` / `mark_dirty`. `dirty` is set where vanilla sets
it: the three height map passes (`populateHeightMap` / `populateHeightMapOnly`), `setBlockWithMetadataAt` (`set_block_in_chunk`),
`setBlockMetadataAt`, `setLightAt` (`set_light`, also when the value does not change), `updateHeightMap` (when the height changed),
`ServerChunkCache.populateChunk` (`markDirty`), `World.notifyBlockEntityChanged` (new `notify_block_entity_changed`, called from
`block_entity_mark_dirty` and from the ports that inlined `markDirty`: chest / dispenser `setItem`, hopper `inv_mark_dirty`, beacon, the
furnace tick and menu stores, the sign update). `lastSaveHadEntities`: `WorldChunk.addEntity` (`section_add`, and `insert_chunk` for entities
listed before their chunk was in the map) and the load of a chunk with an entity list (`spawn_saved_entities`). `lastSaveTime`: the load from
storage. A chunk that was never stored starts dirty (`Chunk::empty`), one read from storage clean (`load_level`). Kept vanilla quirks:
`InhabitedTime`, scheduled ticks, the ticking of spawners / furnaces' fuel counters and lazy biome fills do not dirty a chunk.

**Not vanilla.** A chunk of a world with bands (`ext`, the deep / high worlds) is always written: band writes are not all tracked (a later
slice can give them the flag). Extension writers (`Chunk::set_block` raw, `set_cross`, the `server-relight` engine's `light_run`) set `dirty`.
A first version also wrote every chunk whose block entities were handed out mutably (a net for ports that forget `markDirty`); the oracle
showed it writes the ~10 spawner chunks at every autosave where vanilla does not, so it was dropped for the audited `markDirty` ports.

**Evidence.** Probe `ScenarioChunksave` / suite `worldchunksave` (golden captured on gcp, deterministic): `dirty`, `lastSaveHadEntities`,
`lastSaveTime` of every loaded chunk around two autosaves (900, 1800) with a chest given an item (`markDirty`), stone cubes (blocks, light,
height map), a metadata write and pigs placed; `oracle_chunksave` compares them. The probe clears the entity flag of generation at tick 1 (its
warm-up ticks make the generation's animals walk, which no oracle checks). Cost: `autosave_stall` (env `AUTOSAVE_STALL_RADIUS`, bench only).

**Measured** (`autosave_stall`, release, queued storage, tick thread only; before = every chunk marked dirty, the old behaviour, 3 rounds
of 20 ticks): view 10 (975 chunks) 509 / 383 / 317 ms -> 14 / 21 / 27 ms; view 32 (4225 chunks) 1912 / 1422 / 1415 ms -> 72 / 78 / 70 ms
(what is left is the chunks that have entities: 150-200 of them, written at every autosave as in vanilla).

**Alternatives.** Per-section dirty bits (finer than vanilla, rejected: file bytes would differ). Skipping chunks by comparing NBT hashes
(rejected: the NBT build is the cost).
