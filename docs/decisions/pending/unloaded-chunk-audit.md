# Unloaded-chunk audit (bug class, read-only, 2026-11-11)

Scope: block/entity/light code that touches chunks that may be missing, and code that loads or generates chunks by accident.
Background: on the server, `World::get_block` / `get_block_metadata` / `has_sky_access` / `chunk_at` load or generate a missing chunk
(world.rs:2168-2233, 1728), as vanilla `ServerChunkCache.getChunk` does. A chunk loaded that way has no `ChunkMap` holder, so in the
overworld it is never queued for unload (only holder removal, chunk_map.rs:199, or `unloadAll` for the Nether/End, chunk_map.rs:546).
The client answers 0 / an empty chunk (`empty_for_missing`).

## Findings (most severe first)

1. **Map painting panics over an unloaded chunk** - maps.rs:630 `assert!(is_chunk_loaded_at(..), "a map over an unloaded chunk is not ported")`.
   Scenario: a player holds a filled map while the server view distance is below ~9 chunks. The paint window reaches ~128 blocks
   (plus one pixel row, up to 144 blocks at scale 4) around the player. That happens in single player with the Vulkan render distance
   at 2..8 (integrated_start.rs:95 sets view = render distance), `server_view_distance` 3..8, or a dedicated `view-distance` of 3..8,
   away from the spawn chunks. Effect: the server crashes. Fix (parity): vanilla `getChunkFromBlockCoords` loads or generates the chunk,
   then skips it when `isEmpty()`, so use `chunk_at`. An optional SPX switch could skip unloaded columns instead, to avoid generating
   up to 9 chunks past the view. Confidence: high that the code panics; medium-high that real settings reach it.
2. **Random ticks and the spawner generate chunks outside the held view** - tick.rs:305 `chunk_at` (every chunk in the ticking set)
   and spawner.rs:492 `random_pos_in_chunk`. The radius is `simulation_distance` (1..15) for ticks and that plus 1 for the spawner.
   It is independent of the view distance (lib.rs:1724, integrated_start.rs:92-105). Whenever view < radius+1 (vanilla's 7/8
   with a view under 8, or `simulation-distance` above view-1), each tick generates the ring chunks synchronously on the tick
   thread. They have no holder, so they are never unloaded: memory grows, autosave grows, and the spikes follow the player
   (the "server busy hotspot" class). This is reachable in single player with the default simulation distance 7 and a Vulkan render
   distance of 2..7. Fix: the extensions own both radii, so cap the effective simulation distance at view-1 (`set_simulation_distance`
   and wherever the VK-RD view is set), or tick and spawn only in held chunks when the radius came from the extension. Vanilla
   values with view 10 stay identical. Confidence: high.
3. **Client: no vanilla "sink" in chunks that have not arrived** - mobs.rs:1467 (`living_travel_inner` always applies gravity
   -0.08 * 0.98). Vanilla LivingEntity.java:1129-1135 has a client-only branch: when `isMultiplayer` and the chunk at the entity's
   (int)x/z is not `loaded` (the `EmptyChunk`), velocityY = -0.1 (0 at y <= 0) instead of gravity. I found no port of this branch
   (grep for `-0.1` / `.loaded`). Effect: after login, a teleport, a respawn or an instant dimension change, the local body falls at
   full gravity through empty chunks until they arrive (rubber band, fall damage resyncs). Fix (parity): port the branch in the
   client path. In a deep world, "y > 0" stays the literal 0 for parity; use `min_y` behind the Deep setting. Confidence: medium-high.
4. **Stray chunk leak (vanilla class, amplified by extensions)** - reads past the held area load or generate chunks that stay loaded
   for good. Vanilla does the same (parity), but nothing reclaims them:
   - path finding's WorldRegion: ai.rs:861-868 (range+16, up to 56 blocks; path_ref.rs:189 the same)
   - zombie reinforcements: reinforce.rs:145-148 (`has_solid_top` 7..40 blocks away)
   - spawner group wander, liquids, redstone and observer neighbour updates (bp_observer.rs:93), hoppers via `get_block_entity`
     (block_entities.rs:34), all at the view edge
   - `interaction_tick` re-reading an old mining target after a teleport (interact.rs:158/174)
   Fix: an SPX extension (server-side, with an SP switch) that queues unload for loaded chunks that have no holder, lie outside the
   spawn area and have not been touched for N ticks. The user picks the default. Confidence: medium (the behaviour is certain, the
   impact grows with play time).
5. **server-relight: edge chunks wait forever** - relight_ext.rs:208-245. A chunk is lit only when its -x/-z/-x-z neighbours are
   loaded and populated. View-edge chunks whose outer neighbour never loads stay `light_lit = false` in `pending` for good, so their
   light is never computed by the engine and later block changes there are not relit (relight_ext.rs:417 skips unlit chunks). Lost
   updates at the view edge with `server-relight` on. Fix: light when the neighbours are absent (treat them as dark), or relight
   when the chunk enters a holder. Extension. Confidence: medium-low (check what clients receive for those chunks).
6. **Panics that vanilla answers with `false`** - reinforce.rs:159 `.expect("a reinforcement added in an unloaded chunk is not ported")`
   and silverfish.rs:55 `panic!`. Vanilla `addEntity` returns false. They cannot be reached on a server with a chunk source (the spot
   was read first, which loads the chunk); they can be reached in a source-less world (tests, Studio). Fix (parity): drop the
   entity silently. Confidence: high on the code, low on the impact.
7. **Doc drift** - ai.rs:7 still says "path finding near unloaded chunks: not ported (panics)", but ai.rs:865 now loads like vanilla.
   Fix the comment.

## Checked and fine (vanilla guards kept, new code guarded)
- Scheduled ticks (world.rs:1395-1413, tick.rs:775 = ServerWorld 332/345/421). tickEntity ±32 (entities.rs:875). Collisions
  per column (entities.rs:1614). Liquid drag / fire-lava area (entities.rs:2205/2281). Leaves 2/5, log 5 (world.rs:2602/2619,
  random_ticks.rs:207). Falling blocks and dragon egg 32 (liquid.rs:409, block_use.rs:198). Lightning 10 (lightning.rs:33/117).
  updateLight 17 (world.rs:3022). Chunk light gaps / border (tick.rs:589/642). Block-entity tick (hoppers.rs:83). Sign update
  (signs.rs:83). Local difficulty (monsters.rs:533-535). getLight / getHeight / setLight
  defaults (world.rs:2214-2315).
- New code: observers read only indexed loaded chunks (bp_observer.rs:62); bedrock TNT, jukebox auto, modern boats, sponge, bp blocks,
  pick block, and /setblock /fill /clone (commands/modern.rs:169) are guarded.
- The Deep and tall worlds: band light is memory-only (band_light.rs:52-130). Band reads of a missing chunk load or generate it like
  core reads (world.rs:2141) and parse/deep-gen the band, but collisions and spawner bands look only at loaded chunks (entities.rs:1614,
  spawner.rs:472).
- The far ring and the server LOD service never touch the `World` (they read region files on their own threads: far_ring.rs:4-6,
  lod_service.rs:5-6). Client LOD seedgen is not built yet (QUEUE LOD L5); when it is, use the generator alone (as lod_shots.rs:252
  does), never `World::load_chunk`. Studio previews use a private `World` that never unloads, so gen3d.rs:909/928 `expect` holds.
- Vanilla-parity loads kept on purpose: tickChunks, the spawner, WorldRegion, portals (dimension.rs:194), beds (respawn.rs:140),
  /spreadplayers, the command-block packet (commands/mod.rs:480, creative op).
