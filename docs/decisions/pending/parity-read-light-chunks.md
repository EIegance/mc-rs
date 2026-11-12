# Parity reading audit: light and chunk lifecycle (2026-11-11, read-only)

Scope: every extension off. The Rust server and client (`crates/mc-core/src/world.rs`, `chunk.rs`, `world/{tick,chunk_cache,storage,beds}.rs`,
`entity_nbt.rs`, `crates/client/src/{world_load.rs,net_client/chunks.rs}`, `crates/mc-server/src/{host,chunk_map}.rs`) against
`reference/src/{server,client}` (`World`, `WorldChunk`, `WorldChunkSection`, `ServerWorld`, `ServerChunkCache`, `AnvilChunkStorage`,
`ChunkMap`, `Dimension*`, `WorldData`, `Entity`, `ClientNetworkHandler`, `ClientChunkCache`). No cargo, no oracle run: each item needs a
probe before any fix (parity lane, `docs/ref/PARITY.md`).

## Coverage found (oracle suites)
- Well covered: the light engine itself (`LightProbe`: random `setBlockWithMetadata` edits with a per-edit hash of heights, blocks and
  both light arrays, also at the edge of the loaded area), the light the server streams to a client (`lightstream`, D211), generated
  light (`lightorigin`), portal light (`portallight`), population (`popvan`, `popring`, `villagepop`, `netherpop49`), saves and reloads
  (`savesoak*`, `integratedload`, `listload`), sleeping (`np7psleep`, `np7endsleep`, `sleepquit*`), rain (`b4qrain`, `np7endrain`,
  `golemrain`), long runs (`long1000`, `long1900`), entity / block-entity NBT (`EnbtProbe`, `bentnbt`, `exoticnbt`, `nbtfuzz`, `golemnbt`,
  `spawnernbt`, `blockents`).
- Thin or none: `save-off`; which chunks an autosave writes; a freshly created single-player world (the client's create path);
  a full chunk packet for a chunk the client already has.

## Suspected mismatches

| # | Rust | Java | What differs | How a player notices | Confidence | Probe |
|---|------|------|--------------|----------------------|------------|-------|
| 1 | `mc-core/src/world/chunk_cache.rs:94 chunk_cache_tick` (called unconditionally from `world/tick.rs:224`); the flag lives only in `mc-server/src/lib.rs:566 saving_disabled` | `ServerChunkCache.tick`: the whole unload loop is inside `if (!this.world.savingDisabled)` | With `save-off`, vanilla unloads nothing: queued chunks stay loaded (and keep ticking: block entities, scheduled ticks, entities whose 32-block area is loaded) and nothing reaches the region files until `save-on`; a player coming back takes them off the queue (`loadChunk`). Rust unloads up to 100 per tick and writes them to disk (`unload_chunk_now` -> `write_owned`). | Backups made under `save-off` see region files change mid-copy; furnaces, hopper lines and redstone clocks in chunks the players left stop in Rust, keep running in vanilla while saving is off. | high (code), impact medium for servers that back up with save-off | Dedicated server: `save-off`, a hopper clock + furnace 300 blocks from spawn, the player walks back to spawn, 400 ticks; record `ServerChunkCache.size()` / `hasChunk` of the far chunks, the furnace `CookTime` and hopper slots per 20 ticks, region file bytes; then `save-on` and 20 ticks more. |
| 2 | `client/src/world_load.rs:143 create` (`:213` the gap pass, `:226-249` the save, `:266` the world dropped) + `mc-core/src/world/tick.rs:571 relight_ticking_gaps` | Integrated server: `prepareStartRegion` generates the spawn area and keeps it in memory; the first `ServerWorld.tickChunks` runs `WorldChunk.tick -> lightGaps` for the 15 x 15 chunks round each player, between the other per-chunk work | The client generates the world, runs the gap pass on the 15 x 15 chunks round the spawn chunk, saves and drops it; the integrated server then loads every chunk from disk, where `recheckGap` is all false and `lowestHeight` is 0 (`AnvilChunkStorage.createChunkFromNbt`). In vanilla the outer ring of the 25 x 25 spawn area keeps its gap flags (those chunks are never queued for unload: no chunk holder ever had them) until a player comes within 7 chunks, and the centre is the player's (fuzzed) spawn chunk, not the spawn point's. `lowestHeight` stays the generated one in vanilla's first session (it bounds later `lightGaps` ranges). Entities made by population also get new ids and list order from the reload. | Shadows under overhangs and in ravines 8 to 12 chunks from spawn of a new single-player world stay black in Rust (no later pass relights them), lit once walked near in vanilla. | medium | Integrated-server scenario (as `worldintegrated`): new world, seed fixed, record per-section sky-light CRCs of the 25 x 25 spawn area after the first tick, then teleport the player 10 chunks east, 2 ticks, record again. Rust: the same through `world_load::create` + the integrated server's load. |
| 3 | `mc-core/src/world/storage.rs:849 queue_all_chunks` (`:855 keys.sort()`), used by `autosave_chunks` (`:834`), `save_all_chunks` and the stop save | `ServerChunkCache.save(true)`: `chunks` list order, only `shouldSave(true)` chunks (`dirty`, or `lastSaveHadEntities && time != lastSaveTime`); `WorldChunk.dirty`, `lastSaveHadEntities`, `lastSaveTime` are not modelled | Rust writes every loaded chunk at every autosave and stop, sorted by (x, z). Vanilla leaves a clean chunk without entities as it was on disk: its `InhabitedTime` and `LastUpdate` there stay old (`ChunkHolder.updateInhabitedTime` does not mark the chunk dirty), until it is unloaded. Region sector layout differs too (write order). | After a restart, a clean entity-free chunk near where players stood has more `InhabitedTime` in Rust (regional difficulty: mob gear / enchant chances); otherwise disk only. | high (code), impact low | Dedicated server: player idles 2000 ticks on a chunk without entities (sand desert at day, mobs off), `stop`, read `InhabitedTime` / `LastUpdate` of that chunk and a neighbour from the region file; restart and compare a zombie's gear rolls only if the first part differs. |
| 4 | `client/src/net_client/chunks.rs:135 apply_chunk` / `:192 apply_column` (an existing chunk is kept, its block entities forgotten, the data written over it) | `ClientNetworkHandler.handleWorldChunk(s)` -> `ClientWorld.updateChunk(x, z, true)` -> `ClientChunkCache.loadChunk`: always a new `WorldChunk` | A full packet (or a bulk column) for a chunk the client already holds replaces the object in vanilla: entity lists empty (entities stay in the world list but out of every chunk query until they cross a chunk border), `nextBorderLightCheck` back to 4096 in the overworld, `recheckGap` cleared, `lowestHeight` 0. Rust keeps the old lists and counters. | Rare (the server sends a full packet again only after its own unload packet); a resent chunk's mobs stay hittable / collidable in Rust, not in vanilla, until they change chunks. | low | Client probe: dedicated server sends a chunk twice without the unload (a teleport out and in within one tick, or a forced resend); record on the client `getEntitiesInBox` over the chunk and its `nextBorderLightCheck`. |

## Read and found matching
- `World.updateLight` (`world.rs:3016`): the 32768-entry queue, packed relative coordinates (`|` in the decrease pass, `+` in the
  increase pass), `< 17` Manhattan cut, `length` / `length - 6` capacity checks, decrease-then-increase, the neighbour order; `findLight`
  (`:2928`, its interior fast path only for vanilla bounds or rows 1..254, debug-asserted equal) with the opaque-emitter opacity 1 and the
  `>= 14` early outs; `checkLight` (sky only with sky); `isAreaLoaded` (`maxY >= 0 && minY < 256`, also true for y up to 272 / down to -17).
- `getLight` clamps y, unloaded = the type's default, a missing section = the default where the column has sky access (15 sky light
  in the Nether's empty sections, the vanilla quirk kept); `setLight` creates the section and re-runs `populateHeightMap`; the server's
  `notifyLightChanged` / `notifyRegionChanged` do nothing (`ServerWorldEventListener`), the client's are the `light_dirty` log.
- `WorldChunk.populateHeightMap`, `updateHeightMap` (`& 0xFF`, `onHeightMapChanged` before the height is stored, the 15 / 0 fill, the
  straight-down pass, the five `updateSkyLight` calls), `setBlockWithMetadataAt` (precipitation reset, `y >= height` new-section
  rule, the opacity branches, `recheckGap`), `World.setBlockWithMetadata` (`checkLight` even when nothing changed, old id to the
  neighbours), `lightGaps` / `lightGap` / `updateSkyLight` (x outer, z inner; the 33 x 33 area check), `checkBorderLight` (8 a visit,
  the index split, missing-section edge rule, neighbour order), `getPrecipitationHeightAt`, section counters and `validateBlockCounters`.
- Generators: overworld / End `populateHeightMap`, Nether `resetBorderLightChecks` only, flat: all 16 sections made and two height-map
  passes; client: border checks reset for a partial update or outside the overworld.
- `WorldChunk.populate` (both duplicated `hasChunk` slips kept), `ServerChunkCache.populateChunk` (flag before population),
  `loadChunk` order (unload-queue removal, storage, structure scan, list add, `load()`, populate), `unloadChunk` spawn rule (centre within
  128 blocks, overworld only), `ChunkMap` unload-all for dimensions without a spawn point, the 100-per-tick unload from the `Long` hash
  set, `unload()` + save + entity save order, `prepareStartRegion` (-192..192 step 16, x outer).
- `AnvilChunkStorage` read / write fields and defaults (`TerrainPopulated`, `InhabitedTime` missing = 0, `HeightMap`, sections, `Add`,
  zero `SkyLight` without sky, `Biomes` optional, `TileTicks` window `(cx << 4) - 2 .. + 18`, `t` relative), the relocation bug,
  `lowestHeight` 0 and no gap flags after a load; `Entity.writeNbtWithoutId` / `readNbt` (`Pos` with the sneak offset, motion over 10
  zeroed, `Riding` chain, a mount not written, lead knots never saved).
- Time and weather: `ServerWorld.tick` order (weather, night skip, spawner, chunk cache, darkness, time, scheduled ticks, chunks, chunk
  map, villages, siege, portals, block events), `tickWeather` draws and the `(float)(x +- 0.01)` steps, the rain packets, `getTimeOfDay`
  (Nether 0.5, End 0), `calculateAmbientDarkness` (float `MathHelper.cos`, `/ 16.0` exact), `isRaining` / `isThundering` / `isRaining(x, y,
  z)`, `canSkipNight` (sleep timer >= 100), `wakeSleepingPlayers` + `clearWeather`, `/weather` (times set before the kind check),
  `/toggledownfall`, `DayTime` falling back to `Time`, the other dimensions reading the overworld's time; `tickChunks` per chunk (mood
  sound, border light, gap pass, thunder, ice / snow / cauldron, random ticks with the LCG), the player `checkLight` draw order,
  `ChunkPos` hash set with tree-bin identity order.
- Height extension leaks: none found on the 0..255 path - every band branch is behind `bounds.is_vanilla()` / `has_bands()` /
  `min_y < 0` / `ext.is_some()`, and `server-relight`, `client_relight` and `simulation_distance` default to off / off / 7.
