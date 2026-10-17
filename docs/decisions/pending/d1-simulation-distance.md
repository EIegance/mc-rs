## D-pending: simulation distance - vanilla has none; extension `simulation-distance` (default vanilla 7)

**Vanilla 1.6.4** (reference/src/client/net/minecraft/..., no "simulation distance" setting exists; fixed radii around players):
- Random ticks / ice-snow / lightning / ambient sound / light: `World.purgeTickingChunks` (world/World.java:2037-2052) fills `tickingChunks`
  (a `HashSet<ChunkPos>`, iteration order matters) with the square of radius `int var5 = 7` (15x15 chunks) around every player;
  `ServerWorld.tickChunks` (server/world/ServerWorld.java:238) walks it (`getChunkAt` loads/generates, thunder, freeze, 3 random blocks per section).
- Mob spawning: `NaturalSpawner.tick` (world/NaturalSpawner.java:39-56), `int var9 = 8` (17x17); the outer ring (|d| = 8) is only marked `true`
  and never gets a spawn spot (inner = 7, the same square as the ticks). Called from `ServerWorld.tick` (ServerWorld.java:133-135).
- Entities: `World.tickEntity` (World.java:1457-1461) ticks an entity only if `isAreaLoaded(x-32, 0, z-32, x+32, 0, z+32)` (`var5 = 32`: 5x5 chunks around it
  loaded). So entities tick wherever chunks are loaded with a 2-chunk margin - independent of the 7 / 8.
- Scheduled block ticks: `ServerWorld.scheduleTick` (ServerWorld.java:325-345) needs `isAreaLoaded` with radius 0 around the block (8 only for
  `doTicksImmediately` blocks); the run itself (ServerWorld.java:421) radius 0 again. (The brief's "-8" is only the immediate case.)
- `view-distance` (`DedicatedPlayerManager.java:18`, default 10, asserted 3..15 by `ChunkMap`; the integrated server fixes 10:
  `IntegratedPlayerManager.java:13`) decides which chunks go to a player and when a chunk is queued for unloading
  (`ChunkMap.java:255` -> `ServerChunkCache.unloadChunk`, ServerChunkCache.java:48-59). Chunks within 128 blocks of the spawn point
  (|chunk centre - spawn| <= 128 on both axes) are never queued, in dimensions with `hasSpawnPoint()` (overworld only: Nether and End false,
  Dimension.java:127, NetherDimension.java:54, TheEndDimension.java:62). `MinecraftServer.prepareWorlds` (MinecraftServer.java:196-220) loads
  25x25 chunks (+-192 blocks) around the spawn at start, overworld only.
- Consequence: with view-distance < 7 vanilla still ticks 15x15 (chunks outside the view are loaded and queued for unload again), and chunks
  load only through ticking/spawning/entity needs; the view distance never limits simulation.

**Extension** (not vanilla; absent = vanilla, nothing written to files): `World.simulation_distance` (mc-core world.rs; default
`VANILLA_SIMULATION_DISTANCE` = 7, accepted 1..=15, clamped). It replaces the literal 7 of the server's `tick_chunks` and is the spawner's radius
minus one (`+ 1` replaces the literal 8, keeping the edge ring). Kept as in vanilla: the 32-block entity rule, scheduled-tick rules, spawn-area
rules, `view-distance`, and the multiplayer client's own `ClientWorld.tickChunks` set (7, rendering side).
Inputs: `server.properties` `simulation-distance` (read only when present; never added to the file, so a vanilla file stays byte-identical),
`mc_serve --simulation-distance N` (flag beats property), `HostConfig::simulation_distance` (all three dimensions via
`Server::set_simulation_distance`), the integrated server via env `MC_SIMULATION_DISTANCE`; launcher Settings `simulation_distance`
(default "Vanilla (7)", slider 1..=15) and `server_view_distance` (default "Vanilla (10)", 3..=15 via `MC_INTEGRATED_VIEW`, which already existed
for test runs), both always passed to the Rust client (no leak from the launcher's environment).

**Why this split**: ticking and spawning are what "simulation" means to players (crops, fire, mob density); the 32-block entity rule is a
loaded-chunk safety check and the view distance is network, so changing them would not be "simulation distance". A bigger value generates and
holds chunks beyond the view distance (as vanilla already does for view < 7). A smaller spawn radius scales the mob cap (`cap * chunks / 256`)
by the vanilla formula.
**Alternatives**: also scaling the entity-tick margin (rejected: entities in unloaded chunks would freeze mid-chunk-edge); a separate spawn radius setting.
**Evidence**: mc-core/tests/simulation_distance.rs (default 15x15 / 17x17 chunks; N in 1,2,4 gives (2N+1)^2 ticking and (2N+3)^2 spawner chunks;
two players union; explicit 7 equals default over ticks), host.rs and settings.rs unit tests, launcher env/round-trip test; the existing oracle
suites (oracle_ticks, oracle_leaves, oracle_spawning ...) unchanged (default path).
