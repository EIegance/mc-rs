# mc-core: the game logic (with mc-jvm and mc-golden)

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

This file covers three crates that belong together: `crates/mc-core` (all game logic, about 243k lines of Rust in 533 files under `src/`; 703 `.rs` files with `tests/` and `examples/`),
`crates/mc-jvm` (Java runtime semantics the port needs) and `crates/mc-golden` (the reader of oracle recordings used by tests).
mc-core is far too large to read; this file maps it by module and says where the big phase-2 extensions live.

## 1. Purpose

- **mc-core** is Minecraft Java 1.6.4's server-side game logic ported to Rust "bug-for-bug": blocks, chunks, light,
  scheduled ticks, redstone, liquids, pistons, entities, mob AI and path finding, items, inventories and menus, recipes,
  loot, enchanting, brewing, structures, world generation (overworld, Nether, End, flat, plus our own generators),
  NBT, Anvil region files, level.dat, game rules, scoreboard, statistics, and the per-world tick (`ServerWorld.tick`
  and `World.tickEntities`). It also holds the phase-2 extension logic: villager overhaul (VOX), dynamic mob
  difficulty (DMD), enchanting rework, backports of modern features, the tall/deep world ("the Deep"), LOD data
  production, inventory sorting, fallbacks, and the client-side prediction helpers that share the same `World` type.
- The same `World` type runs on the dedicated server, the integrated (single-player) server, and the client (a
  "multiplayer client world" with `World.is_multiplayer = true`, which skips server-only branches). One code base,
  one set of rules; this is why the client can predict.
- mc-core has **no binary**. Its binaries-to-be are in `mc-server` (`mc_serve`) and `client` (`mc-client`); see
  `./server-and-net.md` and `./client-and-render.md`. The only runnable things inside the crate are tests and
  `examples/` (benches and diagnostics, section 8).
- **mc-jvm** reproduces Java 8 behaviour exactly: `java.util.Random`, `HashMap` iteration order, `StrictMath`/fdlibm,
  `Math.sin/cos` as the oracle JVM computes them per OS, `Double.toString`, Java strings, `java.io` stream failure modes.
- **mc-golden** reads the golden files recorded by the oracle (the original, unmodified 1.6.4 jars run by Java
  probes; see `./tooling-and-oracle.md`) so Rust tests can compare against vanilla.

## 2. Where it sits

```
mc-jvm <---- mc-core ----> mc-backports   (feature switches, ids, stamp file)
 ^   ^           |  \-----> mc-content     (loot tables, atmosphere sim, content packs)
 |   |           |   \----> mc-lod         (LOD store formats; mc-core voxelizes chunks into them)
 |   |           \-------> mc-worldgen-config (GenConfig, WorldBounds, stamps; itself depends on mc-jvm)
 |   \-- mc-golden (dev-dependency of mc-core, mc-jvm, mc-net, mc-server, client)

mc-core is used by: mc-server, mc-net, client, launcher, world-studio
mc-jvm  is used by: mc-core, mc-server, mc-net, client, launcher, world-studio, mc-worldgen-config
mc-lod  is used by: mc-core, mc-server, client, render-vk
```

(Facts from `grep "^mc-core = " crates/*/Cargo.toml` and the same for the others; mc-lod does not depend on mc-core.)

External crates of mc-core (`crates/mc-core/Cargo.toml`): `flate2` + `libz-sys` (static C zlib, so deflate output is
byte-identical to the JVM's), `zstd` (our own chunk packets, region chunk type 5 and LOD blobs), `serde_json`, `zip`
(the backup of a world before an upgrade). Dev: `mc-golden`, `tempfile`.

mc-jvm depends only on `libm = "=0.2.16"` (pinned, for `det_math`). mc-golden depends on `flate2` + `libz-sys`.

**Cargo features of mc-core: exactly one, `perf-layer`** (off by default). There is no `vanilla` or `extensions`
feature: extensions are always compiled in and switched at run time (section 7).

## 3. Module map

`crates/mc-core/src/` (`lib.rs` is a plain list of `pub mod`; module docs at the top of each file name the Java class they port).

### 3.1 Top-level files

| File / dir | What it holds |
|---|---|
| `world.rs` (3.9k lines) + `world/` (283 files, 126k lines) | `World`: the whole simulation (section 4). Almost all game behaviour is an `impl World` block in one file under `world/`. |
| `chunk.rs`, `nibbles.rs` | `Chunk`, `Section` (block ids lower/upper, metadata, light nibbles), chunk NBT read/write (`FORMAT_VERSION = 2`), heightmaps, `BlockPos`. `nibbles.rs`: copy-on-write uniform nibble arrays (0 or 15 stay heap-free). |
| `chunk_bands.rs`, `band_cells.rs`, `client_bands.rs`, `deep_gen.rs`, `deep_beacon.rs` | Tall/deep worlds: `Chunk.ext` bands above y 255 and below y 0, vertical biome cells, the Deep generator, beacon sky below 0. |
| `block.rs`, `block_table.rs`, `block_logic.rs`, `block_entity.rs` | Block registry (`block_table.rs` is generated from the original; do not edit), `registered()`/`by_id()` lookups, block entities as data with NBT. |
| `item.rs`, `item_table.rs`, `item_attrs.rs`, `tool_table.rs`, `item_display_names.rs`, `lang_names.rs` | `ItemStack`, item registry (generated tables), attribute modifiers of equipment, mining speeds. |
| `inventory.rs`, `menu.rs`, `crafting.rs`, `recipe_table.rs`, `anvil.rs`, `enchant.rs`, `potion.rs`, `loot.rs`, `loot/` | `PlayerInventory`, `PlayerMenu` (every click mode, the enchanting table and anvil windows), crafting manager, `EnchantmentHelper`, `PotionHelper`, loot tables (vanilla tables encoded exactly plus content-pack tables). |
| `entity.rs` (4.8k), `entity_nbt.rs` | The `Entity` enum, `EntityBase`, `LivingBase`, `PathMob`, goals, player, projectiles, vehicles; entity NBT (what a chunk saves). |
| `nbt.rs`, `region.rs`, `compression.rs`, `anvil.rs`(menu, not storage), `level.rs`, `atomic_io.rs`, `session_lock.rs` | NBT (`Nbt`, `NbtCompound` over `JavaHashMap`), Anvil `.mca` `RegionFile`, zlib/gzip/zstd, `level.dat` (`WorldData`), atomic file replace, `session.lock`. |
| `game_rules.rs`, `scoreboard.rs`, `stats.rs`, `stats_store.rs`, `stats_json.rs` | `GameRules` (a `TreeMap`), scoreboard + `scoreboard.dat`, achievements/statistics and the per-world stats store. |
| `pending_ticks.rs`, `relight.rs`, `illum.rs` | Pending block ticks (ordered set + hash set as one structure), client relight (not vanilla), helmet enchant Illumination (id 8). |
| `overworld.rs` (+ `overworld/`), `nether.rs`, `end.rs`, `flat.rs`, `biome*.rs`, `biome_layer*`, `noise.rs`, `populate.rs`, `feature.rs`, `tree*.rs`, `structure/`, `village.rs` | World generation: the 1.6.4 chunk generators and their population, features, trees, structure pieces (mineshaft, stronghold, temple, fortress, village, ruins, custom), village data. See `./worldgen-and-studio.md`. |
| `beta/` | The b1.7.3 terrain generator (WG-BETA, our own preset engine; its own randoms). |
| `gen_config.rs`, `worldgen_ext.rs`, `worldgen_upgrade.rs`, `blend.rs`, `gen_draw.rs`, `gen_timing.rs`, `placement_ext.rs`, `custom_feature.rs`, `tree_custom.rs`, `schematic*.rs` | The `worldgen` extension: per-world generator config, chunk stamps, blending next to old chunks, custom features/trees/schematics, world upgrade to deep/tall. |
| `lod_vox.rs`, `lod_ingest.rs`, `lod_seed*.rs`, `lod_cache_admin.rs`, `far_read.rs` | LOD production: chunk -> voxel slabs, ingest worker threads, seed-based far terrain sampler (`SAMPLER_VERSION = 9`), cache admin for the launcher, read-only region reader. See `./lod.md`. |
| `vox_ext/`, `dmd_ext/`, `ench_ext/`, `bp_ext/`, `bedrock_ext/`, `inv_sort/`, `sonar.rs` + `sonar/`, `custom_art/`, `fallback.rs` + `fallback/`, `variants.rs`, `villager_sound.rs` | Pure data and rules of the phase-2 extensions (section 3.3). |
| `perf/` | The performance layer (section 7.3); compiled only with feature `perf-layer`. |
| `server.rs`, `view_order.rs`, `memstat.rs`, `hang_note.rs`, `pos_hash.rs`, `math_helper.rs`, `variants.rs` | Spawn search at start (`init_spawn_point`; the tick loop is not here), chunk-load order of vanilla's player chunk map, leak counters (`MC_MEMSTAT=1`), watchdog breadcrumbs, deterministic hasher for position maps, `MathHelper`. |

### 3.2 `world/` by subject (the 283 files; counts are approximate)

| Files (under `crates/mc-core/src/world/`) | Subject |
|---|---|
| `tick.rs`, `random_ticks.rs`, `chunk_cache.rs`, `chunk_lookup.rs`, `prefetch.rs` | Per-world tick (`tick_server`), weather, ticking-chunk set in Java `HashSet` order, random block ticks, chunk unload queue, chunk lookup cache. |
| `entities.rs` (2.7k), `mobs.rs` (4.8k), `old_ai.rs`, `monsters.rs`, `nether_mobs.rs`, `ai.rs` + `ai/`, `targets.rs`, `walk.rs` | Entity ticking and `Entity.move` collisions, living/mob base ticks, old-style AI, monster spawn rules, `PathFinder`/`PathNavigation` (`ai/path_memo.rs` memoizes searches), target selection, player walking. |
| `spawner.rs`, `mob_spawner.rs`, `spawn_eggs.rs`, `biome_mobs.rs`, `variants.rs`, `dormant.rs` | `NaturalSpawner.tick`, mob spawner blocks, eggs, biome mob lists, content-pack variants, DORMANT-MOBS. |
| `pets.rs`, `horses.rs`, `horse_*.rs`, `ocelot.rs`, `golems.rs`, `witch.rs`, `wither.rs`, `dragon.rs`, `the_end.rs`, `silverfish.rs`, `zombies.rs`, `siege.rs` | Specific mobs and events. |
| `combat.rs`, `protection.rs`, `effects.rs`, `potions.rs`, `brewing.rs`, `fire.rs`, `lightning.rs`, `hazards.rs`, `drops.rs`, `orbs.rs` | Damage, status effects, potions, fire, lightning, drops, XP. |
| `explosion.rs`, `bedrock_tnt.rs`, `ray_shapes.rs`, `vec3_pool.rs` | Explosions (ray tracing, `Vec3dPool` counter), breakable bedrock extension. |
| `liquid.rs`, `redstone*.rs`, `pistons.rs`, `rails.rs`, `hoppers.rs`, `dispense.rs`, `chests.rs`, `signs.rs`, `beacon.rs`, `block_use.rs`, `item_use.rs`, `mining.rs`, `tools.rs` | Block behaviours and player block/item interaction. |
| `vehicles.rs`, `boats.rs`, `boats_modern.rs`, `leash.rs`, `hanging.rs`, `projectiles.rs`, `fishing*.rs`, `fireworks.rs` | Carts, boats, leads, paintings/frames, arrows and throwables, fishing. |
| `players.rs`, `spectator.rs`, `beds.rs`, `client_player.rs`, `client_predict.rs`, `client_ticks.rs`, `client_mobs.rs`, `net_smooth.rs` | Server player construction, spectator mode, beds, client-side helpers (predicted use, projectile ticks on the client, mob smoothing). |
| `storage.rs` (1.9k), `anvil.rs` (world-side), `band_load.rs`, `band_light.rs`, `band_biomes.rs`, `deep_hunt.rs`, `dimension.rs`, `portal.rs` | Region storage with the File IO thread, vertical band loading/light/biomes, Deep rules, dimension statics and the Nether/End swap, portals. |
| `light_engine.rs`, `relight_ext.rs` | Extension `server-relight`: Starlight-style light engine (not vanilla). |
| `trade.rs`, `villagers.rs`, `village_blocks.rs`, `vox/` (50k lines, 100+ files), `vox_view.rs`, `vox_barrel.rs` | Vanilla villagers/villages and the VOX runtime. |
| `dmd.rs`, `dmd_parkour.rs`, `dmd_pursuit.rs` | Dynamic Mob Difficulty world side. |
| `enchanting.rs` | Enchanting table world side (bookshelf count, menu Random). |
| `bp_*.rs`, `jukebox_auto.rs`, `boats_modern.rs`, `fishing_modern.rs` | World side of the backports. |
| `maps.rs`, `summon.rs`, `locate.rs`, `sb.rs`, `loot_sites.rs`, `reinforce.rs` | Maps, `/summon`, `/locate`, scoreboard hooks, loot sites, structure reinforcement. |
| `*_tests.rs` (about 100 files, 48 of them under `vox/`) | In-crate unit/regression tests placed next to the subject (`bp*_tests.rs`, `deep_*_tests.rs`, `dmd_ai_tests.rs`, `dormant_tests.rs`, ...). |

### 3.3 Phase-2 extension directories (pure side) and their world side

| Extension | Pure data/rules | World side (applies it to a `World`) | Master field on `World` | Design doc |
|---|---|---|---|---|
| VOX villager overhaul | `vox_ext/` (31 files: config, ranks, levels, needs, forge, threats, cleric, trades, moments, ...) | `world/vox/` (50k lines) | `vox: Option<Box<VoxWorld>>` | `docs/extensions/villagers/PLAN.md` |
| Dynamic Mob Difficulty | `dmd_ext/` (config, curve, state, aim) | `world/dmd.rs`, `dmd_parkour.rs`, `dmd_pursuit.rs`, `ai/` (approach mode) | `dmd: Option<Box<DmdWorld>>` | `docs/extensions/dynamic-mob-difficulty-design.md` |
| Enchanting rework | `ench_ext/` (config, table, power, repair economy, anvil, hoes) | `PlayerMenu::button_click_ext`, `anvil_update_result_ext` in `menu.rs`; `world/enchanting.rs` | none (the menu is told) | `docs/extensions/enchanting-rework-design.md` |
| Backports (modern features) | `bp_ext/` (27 files, one per feature group) + `mc-backports` | `world/bp_*.rs`, `boats_modern.rs`, `fishing_modern.rs`, `jukebox_auto.rs` | `backports: mc_backports::Backports` | `docs/extensions/backports/PLAN.md` |
| Breakable bedrock | `bedrock_ext/mod.rs` | `world/bedrock_tnt.rs` | `bedrock_tnt: Option<Box<BedrockTnt>>` | `docs/decisions/pending/bedrock-tnt.md` (named in the code, file not in the repo) |
| Mob caps, spawn light | `MobCaps` in `world.rs` | `world/spawner.rs`, `monsters.rs` | `mob_caps`, `monster_spawn_block_light_limit`, `simulation_distance` | `docs/extensions/mob-caps-and-spawn-light.md` |
| Ragdolls | none in core beyond hooks | simulation in `crates/mc-server/src/ragdoll/` (Rapier3D 0.36.1, `enhanced-determinism`) | `ragdoll_hold`, `ragdoll_limp`, `ragdoll_mob_odds`, `ragdoll_corpses_new` | `docs/extensions/ragdoll/PLAN.md` |
| Deep / tall worlds | `chunk_bands.rs`, `deep_gen.rs`, `band_cells.rs`, `mc_worldgen_config::WorldBounds` | `world/band_load.rs`, `band_light.rs`, `band_biomes.rs`, `deep_hunt.rs` | `bounds: WorldBounds` (private; `World::bounds()` / `set_bounds()`) | `docs/extensions/worldgen/PLAN.md` |
| Inventory sorting | `inv_sort/` (15 files, the click planner) | used by client/server | none | `docs/extensions/inventory-sorting-design.md` |
| Spawn sonar | `sonar.rs`, `sonar/` | `sonar_requests` on `World`, `mc-server` ticks it | `sonar_requests` | `docs/extensions/spawn-sonar/` |
| Custom art | `custom_art/` (blocks 232..=239, items 2400..=2419, of which 2400..=2402 are used) | blocks/items/windows 13, 14 | none | `docs/extensions/custom-art/PLAN.md` |
| Fallbacks | `fallback.rs` (the stand-in table), `fallback/world_file.rs` | whole simulation (unknown ids become placeholders) | none (always on) | `docs/extensions/fallbacks/SPEC.md` |
| Content packs (Studio) | `variants.rs`, `loot.rs` | `world/variants.rs`, `loot_sites.rs` | `variants`, `loot` | `docs/extensions/studio/PLAN.md` |

## 4. Main types and data flow

### 4.1 `World` (`crates/mc-core/src/world.rs`, `pub struct World`)

One `World` is one dimension. It owns: the loaded chunks (`chunks: ChunkLookup`, plus `chunk_list` in load order),
the pending-tick structure (`ticks: PendingTicks`, `ticks_this_tick`), entities (`entity_map` by id, `entity_order`
for list-order ticking, per-section entity columns for area queries), `time`/`day_time`, `weather`, `game_rules`,
`random` (the `World.random` `JavaRandom`), `random_tick_lcg`, the optional chunk source (`source: Option<Box<ChunkSource>>`,
the generator), storage (`storage: Option<RegionStorage>`), player lists, and the extension runtimes (`vox`, `dmd`,
`backports`, `bedrock_tnt`, `mob_caps`, `bounds`, ...). `World::new(has_sky_light)` builds a plain **vanilla** world:
every extension field is off/None/vanilla by default.

The Nether is a second `World`; the server swaps the active one into one slot (`Net::swap_to`) and the statics
vanilla shares between worlds (`world/dimension.rs`) move with it.

`ServerHooks` (`world.rs`): a trait the server implements so that code inside `World` (which cannot own sockets) can
reach packets: `entity_event` (entity tracker input), `player_tick` (`ServerPlayerEntity.tick()` runs inside
`tickEntities`), `chunk_map_tick`, `command_block_run`. `EntityEvent` (Added, Removed, Sound, Pickup, Equipment,
BlockEvent, ...) is what the world reports back in vanilla order.

### 4.2 Entities (`entity.rs`)

`pub enum Entity` is closed on purpose: `FallingBlock, Item, PrimedTnt, Firework, Thrown, Bobber, Arrow, Fireball,
XpOrb, Bat, PathMob(Box<PathMob>), Player(Box<PlayerEntity>), EnderEye, Crystal, Minecart, Boat, Hanging`. Path-finding
mobs share `PathMob`, told apart by `MobKind`. Common state: `EntityBase` (position, motion, box, ids, riding) ->
`LivingBase` (health, effects, modifiers) -> `MobBase`. The world ticks a clone of an entity and stores it back, so every
variant's state must be `Clone` (`Entity::clone_from` reuses buffers). Goals: `enum Goal` (each goal with its state),
`GoalSelector`, `TargetSelector`. Float fields keep Java's `f32`/`f64` split.

### 4.3 One tick (`world/tick.rs`, `world/entities.rs`)

The tick loop itself lives in `mc-server` (`Server::tick_with`, `crates/mc-server/src/lib.rs` line 2505; it calls the two below at about 2535); mc-core exposes two
calls per dimension, in this order each server tick: `World::tick_server()` then `World::tick_entities()`
(`tick_sandbox(players)` = both, for tests/sandbox). Order inside `tick_server` (vanilla `ServerWorld.tick`):

1. `vec3_pool.tick()`, `tick_weather()`, sleep check (skip night), `refresh_calendar()`.
2. `natural_spawner_tick` if `do_mob_spawning` (creatures every 400 ticks).
3. `chunk_cache_tick()` (unload up to 100 chunks); `band_tick()` when bounds are not vanilla.
4. ambient darkness; time/day time (+1 in the overworld only; the other dimensions read the overworld's).
5. `jukebox_play_tick()`, `do_scheduled_ticks(false)` (at most 1000 due ticks, with `World.random`), `tick_chunks()`
   (ticking set around players in `HashSet` order, 3 random ticks per section from `random_tick_lcg`, lightning, snow/ice).
6. `light_flush()` if `server_relight`; then `ServerHooks::chunk_map_tick` (block changes go to players).
7. `villages_tick()`, `vox_tick()` (only if `vox.is_some()`), `village_siege_tick()`, `portal_forcer_tick()`,
   `do_block_events()` (pistons), `bedrock_tick()` (only if `bedrock_tnt.is_some()`).

`tick_entities()` (`world/entities.rs`): idle timeout when no players (stops after 1200 calls), global entities
(lightning) first, removal of unloaded-chunk entities, `dmd_update_detect()`, then every entity in list order
(`tick_entity(id)`), riders ticked by their vehicle, removed entities taken out where the loop reaches them, then
block entities. The server then runs its own per-tick steps (`ragdoll_tick`, `entity_map_tick`, `sonar_tick`, VOX
title flushes) after these.

### 4.4 Blocks and callbacks

`set_block_with_metadata` (`world.rs`) is the single write path. It runs the old block's `onRemoved`, the new block's
`onAdded`, height-map and light bookkeeping, in vanilla order. `REMOVABLE` / `PLACEABLE` (164-entry id lists) and the
bitmaps `REMOVED_CALLBACK_MAP` / `ADDED_CALLBACK_MAP` say which blocks have verified (no-op or ported) callbacks; any
other id panics, so nothing silently diverges (section 9). Block ids above `MAX_VANILLA_BLOCK_ID = 173` are ours
(`block::is_extension_block`); the lookup order for an id the vanilla table lacks is: `fallback::lacks_block` ->
`bp_ext::blocks::by_id` -> `custom_art::block_props` -> `sonar::block_props`, else the fallback placeholder
`fallback::UNKNOWN_BLOCK`.

### 4.5 Storage and loading

`ChunkSource` (`world.rs` ~3320) wraps a generator (`OverworldGenerator`, Nether, End, flat, beta, ...).
A world asked for an unloaded chunk loads it from `RegionStorage` (`world/storage.rs`) or generates and populates it
(population order matters: `view_order.rs` reproduces vanilla's chunk load order, because features spill into
neighbours). Saves: chunk NBT is built on the tick thread at the moment vanilla builds it and queued to a "File IO Thread".

## 5. Threading and timing

The simulation of one `World` is **single-threaded** (the server tick thread; the client's world on its own game
thread). Determinism concerns drive everything; the threads below never change observable results.

| Thread | Where | Purpose |
|---|---|---|
| "File IO Thread" | `world/storage.rs` (`io_thread`) | queued chunk writes: encode, compress, put into region file; `flush` waits for the queue (`set_async_io` turns it on; the servers do) |
| perf-layer workers | `perf/pool.rs` | pure work ahead of need: terrain, Deep sections, region reads (feature `perf-layer` only) |
| `lod-*` threads | `lod_ingest.rs`, `lod_seed_src.rs` (`lod-seed-N`, 256 MB stack) | LOD voxelizing/ingest and seed sampling off the frame/tick thread |
| `lod-open`, `lod-close` | `lod_ingest.rs` | open/close a cache without blocking the game thread |
| scoped big-stack threads | `world/beta_pop.rs` (64 MB), `world/explosion.rs` (nested explosions, via a raw `*mut World` handed to one thread at a time) | deep recursion (liquid chains, nested explosions) |
| far reader | `far_read.rs` (`FarReader`, called from server reader threads) | read-only chunk copies from the region files for the far ring |

Other notes:

- `BlockBounds` (`world.rs`) is an `Arc<Mutex<..>>` shared by the integrated server's client and server worlds, because
  vanilla's `Block` objects hold shared mutable bounds; a client ray trace and a server collision query overwrite each
  other's leftovers exactly as in a JVM.
- `pos_hash.rs`: fast deterministic hasher for maps keyed by chunk/block positions. Those maps' iteration order was
  already arbitrary (std `RandomState`); anything whose **order** is observable uses `mc_jvm::JavaHashMap` instead.
- Identity hashes (`world/tick.rs` `IdentityHashes`, HotSpot's xorshift): vanilla's ticking-chunk order depends on
  `System.identityHashCode`, which is not reproducible run to run; the port hands out values from the same generator.
  Tests supply the original's recorded values.
- A watchdog in `mc-server` reads `hang_note.rs` (relaxed atomic "what was the tick doing") when no tick finishes for 90 s (`MC_WATCHDOG_SECONDS`; started by the integrated server only, `mc_serve` has none).
- Time: 20 ticks/s; `world.time`, `day_time`, `played_ticks` (F3 day counter, kept by the host in `data/mcrs_played.dat`).

## 6. Files, formats and versioning

| Thing | Where | Version / rule |
|---|---|---|
| Region files `region/r.X.Z.mca` | `region.rs` | Vanilla layout (1024 locations, 1024 timestamps, 4096-byte sectors). Chunk compression byte 1 gzip, 2 zlib, **5 zstd** (`COMPRESSION_ZSTD`; ours: ZSTD-WIRE). A zstd frame starts with its magic; `compression::is_zstd`. |
| Chunk NBT | `chunk.rs` | `FORMAT_VERSION = 2` (`MCRS.Format`). Record without the key = format 1 (vanilla Anvil shape). Format 2 adds `MCRS.Bands` (`MinY`, `MaxY`), `MCRS.Heights` (256 big-endian u16), and per-band zlib NBT blobs `MCRS.Deep` / `MCRS.High`. Other `MCRS.*` keys: `Gen` (generator stamp: config hash + engine), `DeepCfg`, `Cross`, `Jukebox`, `Gaps`, `LowestHeight`. Unknown newer records are read raw and written back untouched. |
| Anything not vanilla in NBT | keys start `MCRS.` or contain `:` (mod-style keys) | a vanilla export strips them by that rule alone |
| `level.dat`, player data | `level.rs`, `compression.rs` | gzip; `loadData` falls back to `level.dat_old` as vanilla does |
| `session.lock` | `session_lock.rs` | newest owner wins; a process that finds another start time stops saving |
| Atomic replace | `atomic_io.rs` | `<file>.tmp`, sync, rename (never an empty/partial file) |
| VOX villager `Vox` compound | `world/vox/nbt.rs` | `VERSION = 7` (bump with every key added; a higher version is read raw and written back untouched) |
| `mcrs_villages.dat` | same | `VILLAGES_VERSION = 5` |
| `<world>/mcrs/fallbacks.json` | `fallback/world_file.rs` | `FORMAT = 1`; written on every save with the rows of this build; `fallback::FLOOR_LEVEL = 32` is the rollback floor |
| `<world>/mcrs/backports.json` | `mc_backports::stamp` | which backport blocks the world holds (`bp_blocks_used`) |
| `<world>/worldgen/` | `worldgen_ext.rs`, `mc_worldgen_config::store` | the world's own generator config, versioned; `bounds.txt` for tall/deep worlds |
| Enchant repair history | `ench_ext/repair.rs` | `FORMAT_VERSION = 1` (i8) |
| Custom art tag | `custom_art/tag.rs` | `LOOK_VERSION = 2` |
| Inventory sort file `rust-sorting.txt` | `inv_sort/store.rs` | `FORMAT = 1` |
| LOD seed sampler | `lod_seed.rs` | `SAMPLER_VERSION = 9` (a change invalidates cached far terrain) |
| Client LOD cache | `<game dir>/lodcache/<server>/<world>/` | admin in `lod_cache_admin.rs` |

Cross-build compatibility is `COMPAT` in `crates/mc-update/src/lib.rs` (currently 56); fallbacks' `since` values must be
`<= COMPAT` (a test in mc-net checks it). Since 2026-10-26 no compatibility with the original client/server/world
files is required for new work (CLAUDE.md rule 3), but formats are versioned so older worlds of ours still load.

Block ids: vanilla 0..=173; ours: backports 200..=231 (VOX blocks inside it), custom art 232..=239, sonar 240; items 2400..=2419
(custom art; 2400..=2402 used), 2300..=2399 reserved (backports). Enchantment ids 8 (illumination), 61, 62 (backports). The mod-system allocator
(`docs/decisions/pending/item3-mod-system.md`, planned) must skip these. Ids go up to 4095 (`Add` nibble array in `Section`).

## 7. Settings, extensions and the vanilla path

### 7.1 How a setting reaches mc-core

mc-core does **not** depend on `mc-settings`. The registry rows live in `crates/mc-settings/src/registry.rs` (see
`../EXTENSIONS.md`); the **host** (`mc-server` for dedicated and integrated servers, `client` for its own sandbox)
reads them and sets public fields on `World` or calls setters. Examples (`crates/mc-server/src/lib.rs`):
`self.world.mob_caps = caps;` (about line 2012), `w.bedrock_tnt = ...` (2038), `w.vox = Some(Box::new(vox))`
(`vox_net.rs`), and `Server::set_mob_difficulty` (sets `World.dmd` on all three dimensions, each with a Random seeded from its seed).

| Setting key (server.properties / registry id) | mc-core field or entry | Default in a plain `World` |
|---|---|---|
| `simulation-distance` | `World.simulation_distance` (vanilla 7; range 1..=15) | 7 |
| `monster-spawn-max-light` | `World.monster_spawn_block_light_limit` (0..=15; 7 = vanilla) | 7 |
| `mob-cap-monsters`, `-animals`, `-ambient`, `-water`, `-split-monsters`, `-monsters-surface`, `-monsters-underground`, `deep-mob-cap`, `mob-cap-deep-*` | `World.mob_caps: MobCaps` (`MobCaps::VANILLA` 70/10/15/5) | vanilla |
| `mob-difficulty` | `World.dmd` | `None` |
| `villager-overhaul` + `vox-*` parts (`levels, economy, happiness, guards, patrols, cleric-magic, cleric-summon, village-life, hostile-villages, village-work`) | `World.vox`, parts in `vox_ext::VoxParts` | `None` |
| `enchanting-rework` | `ench_ext` called from the menu | off |
| `breakable-bedrock` | `World.bedrock_tnt` | `None` |
| `bp_*` (backports) | `World.backports` (`mc_backports::Backports`), plus process flags from `bp_ext::set_process_flags` | none |
| `server-relight` | `World.server_relight` | false |
| `dormant-mobs`, `crowd-push-cap` | `World::set_mob_perf` -> `mob_perf: MobPerf` (`MobPerf::OFF` = vanilla) | off |
| `deep-hunt`, `deep-no-portals` | `World::set_deep_rules` (`DeepRules::OFF` = vanilla) | off |
| `worldgen` | `worldgen_ext` + `World::set_bounds` | vanilla bounds `0..256` |
| `spectator_mode`, `modern_commands`, `illumination_enchant`, `ca_enabled` (registry ids) | `world/spectator.rs`, `world/summon.rs`/`locate.rs`, `illum.rs`, `custom_art` | per row |

### 7.2 The rule that keeps vanilla intact

Every extension hook starts with a test of its own switch (`self.vox.is_some()`, `self.backports.is(Feature::X)`,
`self.dmd.is_some()`...) and with the switch off draws no `Random`, sends nothing, changes no field. The comments say
this explicitly in each module header ("with the extension off ... nothing in here is reached"). A test that builds
`World::new(..)` therefore sees vanilla, which is what the oracle differential tests rely on. When you add an extension,
keep that property: the first line of every entry is the switch test, and extension state that vanilla code reads must
default to vanilla (`MobCaps::VANILLA`, `VANILLA_SIMULATION_DISTANCE`).

Not vanilla but always on and with no setting (lossless): `pos_hash`, `nibbles` uniform storage, path memo,
`chunk_lookup`, `push_fused`, `pending_ticks` buckets. These must return exactly what the dense/old structure returned.

### 7.3 The "perf layer" and the "vanilla export"

- **Performance layer** (`crates/mc-core/src/perf/`, cargo feature `perf-layer`, design in `docs/PERF.md` round 2).
  Pure functions of the seed and position (`terrain.rs`: `OverworldGenerator::generate`; `deep.rs`: Deep sections;
  `region_io.rs`: region read-ahead and write-behind compression) are computed ahead of need on worker threads
  (`pool.rs`: a keyed pool; a job still queued is withdrawn and done inline). The tick thread takes a result at the exact
  moment and in the exact order the faithful core would have computed it, and discards a result if its inputs changed
  (a generator swapped, region sectors rewritten). Nothing draws a game `Random`, assigns an id or touches an identity
  hash. Predictions come from `world/prefetch.rs`. Switches: build feature `perf-layer` (on in shipped builds:
  `client/perf-layer` and `mc-server/perf-layer` enable `mc-core/perf-layer` plus mimalloc); run time `MC_PERF_LAYER=0`
  turns it off, `MC_PERF_WORKERS=N` (default half the CPUs, 1..8), `MC_PERF_JITTER=SEED` (random 0-2 ms sleeps, for determinism stress tests).
  Both profiles (with/without the layer) are tested; the output must be identical.
- **Vanilla export** (phase 1 only; `docs/ref/PARITY.md` item 4, `docs/PROJECT_BRIEF.md` goal G3): saving a world in a
  form the original 1.6.4 server can open. Anything not vanilla lives under `MCRS.*` / namespaced keys so a strip pass can remove it
  (`custom_art::strip`, the sonar strip, `fallback::stand_in_block/item` rows). Tests `tests/end_export.rs` and `tests/nether_export.rs`
  (`#[ignore]`, run by `tools/scripts/check_end_export.py` and a Nether twin) write a generated End/Nether and let the original
  server load and re-save it. It is **no longer required for new work**, but `land.py --full` still runs the export check (`--export`).

## 8. Entry points

mc-core has no `main`. A newcomer starts here:

- Make a world and tick it: `World::new(has_sky_light)`; set `world.source = Some(Box::new(ChunkSource::new(seed, WorldGeneratorType, structures)))`
  (`world.rs` ~3376; `ChunkSource::new_end(seed)` for the End); optionally `world.storage = Some(RegionStorage::new(dir))`;
  `world.load_chunk(cx, cz)`; `world.tick_sandbox(vec![(x, y, z)])`. Example: `crates/mc-core/tests/sandbox_tick.rs`.
- Start-up of a fresh server world: `server::init_spawn_point` (`server.rs`), `place_bonus_chest`.
- Block read/write: `World::get_block`, `get_metadata`, `set_block_with_metadata` (`world.rs`).
- Entities: `Entity` enum, `World::tick_entities`, spawn helpers in `world/entities.rs` and `world/spawn_eggs.rs`.
- Items/menus: `item::ItemStack`, `menu::PlayerMenu`, `crafting::result` / `result_with` / `result_in`.
- Persistence: `chunk::Chunk::write_nbt` / `write_nbt_banded`, `region::RegionFile`, `level::WorldData`, `world::storage::RegionStorage`.
- Language helper: `math_helper` (`MathHelper`), `mc_jvm::JavaRandom`.

`crates/mc-core/examples/` (run with `cargo run --release -p mc-core --example <name>`): `worldgen_bench`, `worldgen_scan`,
`wg_perf1_bench`, `wg_perf1_profile`, `wg_gates` (tall/deep gates), `cave_bench`, `blend_demo`, `blend_quality/`,
`lod_seed_bench`, `light_dump_check`, `tick_census`, `zbench`. Wrapper scripts: `tools/scripts/wgbench.py`, `wg_gates.py`
(see `docs/ref/COMMANDS.md`).

## 9. Invariants and gotchas

### 9.1 Porting conventions (`docs/ref/CONVENTIONS.md`, `crates/mc-jvm/src/lib.rs`)

- **Port statement by statement.** Keep Java's evaluation order, left-to-right association, short-circuit order (it decides
  how many `Random` calls happen), the `f32`/`f64` promotion points (`int + float` is float; `x < i` with float `x` is
  `x < i as f32`), and truncating `/`.
- **Integers wrap**: use `wrapping_add/sub/mul/div/rem` (also `/` and `%`: `i32::MIN / -1` is `MIN` in Java). `as` casts of
  float to int saturate and map NaN to 0, exactly like Java, so they are fine.
- `float % float`: use `mc_jvm::java_frem` / `java_drem` (NaN bits are OS-dependent in the oracle JVM).
- **Math**: `StrictMath` = fdlibm in `mc_jvm::strict_math` / `strict_trig`; never the platform libm. `Math.sin/cos` as the
  game's `MathHelper` uses a 65536-entry table. `java.lang.Math.sin/cos/pow` are JIT/OS dependent: `mc_jvm::java_math`
  picks the behaviour of the platform the port runs on (x87 model on Linux, fdlibm on Windows; D220, D240).
- **Our own generators** (Studio presets, regions, volcanoes, the Deep, config-time curves) must give identical bits on
  Windows clients and Linux servers (the client's seed-based LOD must equal the server): use `mc_jvm::det_math`
  (pure Rust, pinned `libm`, no FMA surprises). `crates/mc-core/clippy.toml` bans `f64::sin/cos/atan2/exp/ln/powf/...`
  (`disallowed-methods`); `lib.rs` allows it crate-wide and individual worldgen modules turn the ban on with
  `#![deny(clippy::disallowed_methods)]`. Vanilla worldgen is exempt (it is oracle-tested against Java).
- **Keep vanilla bugs.** Document them in a doc comment and in `docs/DECISIONS.md` (grep it; never read it whole).
- Literal ports may trip clippy: add a module-level `#![allow(...)]` with a one-line reason; do not restructure the logic.
- Java `HashMap`/`HashSet` whose iteration order is observable (NBT compound writing, the ticking set, the spawner's
  chunk map, the scoreboard) are `mc_jvm::JavaHashMap` with keys implementing `JavaKey` (`hash_code`, `java_equals`,
  `compare_to`, `identity_hash`); it reproduces JDK 8 resize/tree-bin behaviour (D17, D28).

### 9.2 Not-ported paths panic (never guess)

- Where behaviour is not ported or not verified, the code **panics** with a message that contains "not ported"
  (examples: `anvil.rs` "an enchantment tag of another type is not ported"; unloaded-chunk access; a block whose
  `onRemoved`/`onAdded` is not in `REMOVABLE`/`PLACEABLE`; flag-1 neighbour updates). Panics are how tests found vanilla behaviour.
- `docs/NOT_PORTED.md` is **generated** by `python -I tools/scripts/np_triage.py --write-not-ported` (it scans
  `crates/**/*.rs` for panic/assert/expect/`todo!`/`unimplemented!` messages with "not ported"). It lists 136 game-path
  sites by area (9 open, 127 kept "D"). `np_triage.py --check` (part of verify) fails when a site is neither a row nor in
  `tools/scripts/np_kept.txt`. It matches file + message, not line numbers; `land.py` regenerates it on merge. **Grep it, never read it whole.**
- Extension content (ids above vanilla) must never hit a vanilla "not ported" panic: `block::is_extension_block(id)` is the
  guard; such ids fall back to `Block` defaults.
- An id this build does not know above vanilla becomes a placeholder (`fallback::UNKNOWN_BLOCK` / `UNKNOWN_ITEM`): solid,
  unbreakable, non-ticking; the raw id survives load, play and save. **Every new block, item, entity kind or block entity
  adds its row in `fallback.rs` in the same commit** (completeness tests in `fallback/tests.rs`, `entity_fallback` /
  `be_fallback` are exhaustive matches).

### 9.3 Other rules from the code

- Chunk population depends on chunk **load order** (`view_order.rs`) and the big-oak state per biome (D31): do not reorder loads.
- Save formats: bump the version with every key added to a known record (VOX `VERSION` comment explains why); read unknown
  higher versions raw and write them back; a record that fails to parse must not fail the chunk/world load.
- Block entity of a block the build lacks is kept (`KeptBlockEntity`); unknown entities are kept in `foreign_entities`.
- Light: vanilla light bugs are kept unless `server-relight` is on; `relight.rs` is the client's relight (not vanilla).
- `World::new` is vanilla; hosts opt in. Some switches (dormant mobs) are "default on for a dedicated server, off in `World::new`".
- Never draw from `World.random` in a mod/extension tick hook unless you mean to shift every later weather roll, random tick
  and scheduled tick (`world/tick.rs` module doc). Extensions own their own Randoms (`DmdWorld`, `BetaGenerator`, ...).
- Entity ids are `u64` (`EntityBase.id`); `network_id` is the protocol id. Dragon parts, ragdoll sets and the tracker use them.
- `ragdoll_hold` makes a corpse stay past death tick 20; `entity_nbt.rs` saves it at tick 19 so a reload cannot see a half-dead body.

## 10. Tests

mc-core has about 2350 `#[test]` functions in `src/` and about 880 in `tests/` (counts by grep).

| Kind | Where | Needs goldens? |
|---|---|---|
| Differential (oracle) | `crates/mc-core/tests/oracle_*.rs` (38 files: blocks, chunk, light, nbt, region, noise, terrain, layers, structures, population, ticks, villager nbt, items, recipes, stats file, ...) | **Yes**: `oracle/golden/*.golden` (not in git; recorded by `python -I tools/scripts/oracle.py` on a machine with the original jars; they live on the VMs) |
| Worldgen / WG (`wg_*.rs`, `worldgen_*.rs`, `blend_*`, `tree_*`) | `tests/` | `worldgen_frozen` / `worldgen_digest` use `tests/data/*.txt` (committed digests: a deliberate generator change must update them with a reason) |
| Extension behaviour | `tests/` (`mob_caps.rs`, `monster_spawn_light.rs`, `ench_*.rs`, `bedrock_tnt.rs`, `inv_sort*.rs`, `custom_features.rs`, `portal_pending.rs`, `simulation_distance.rs`, `snow_golem_damage.rs`, ...) and `src/world/*_tests.rs`, `src/world/vox/*_tests.rs`, `src/*/tests.rs` | No |
| Config pins | `tests/dmd_config_defaults.properties`, `ench_config_defaults.properties`, `ench_golden.txt` | No (committed) |
| Export checks | `tests/end_export.rs`, `tests/nether_export.rs` | `#[ignore]`, driven by scripts with env vars |
| Benches / probes | `examples/`, `world/vox/*_bench*`, `world/ent_collide_bench.rs` | no |

Running:

- A single crate (heavy; run on a VM, not the user's PC): `python -I tools/scripts/remote.py test -- --profile release -p mc-core`
  (add `-k <name>` filters; see `docs/ref/COMMANDS.md`). Whole workspace in parallel: `python -I tools/scripts/testpar.py`
  (profile `checked` = release speed with overflow checks and debug assertions).
- Locally for a small slice: `cargo test -p mc-core --release <test_name>`; tests that load goldens panic with
  "cannot read golden file ... Generate it with: python -I tools/scripts/oracle.py" when they are missing.
- Agents run `python -I tools/scripts/preland.py --quick` (feature lane); `land.py --full` is the build gate (release profile
  with the perf layer, vanilla export, one clippy pass; `--full-both` adds the checked profile and the second passes). A new or changed test runs 3 times in the flake gate; known flaky tests
  go in `tools/flaky_tests.txt`.
- Clippy must be clean for `--all-targets`. The perf-layer feature set is the one used for the quick pass.

### mc-jvm and mc-golden specifics

- mc-jvm tests: unit tests inside each file plus `oracle`-driven ones that use mc-golden (e.g. `javamath2.golden`, 126000
  recorded `sin/cos/%` inputs; `strict_math` against fdlibm recordings; `hash_map` against recorded iteration orders).
- mc-golden is dev-only. File format (written by `oracle/java/src/oracle/Probe.java`): one record per line,
  `<op> <token> ...`, tokens `i:<i32>`, `l:<i64>`, `z:<0|1>`, `f:<f32 bits hex>`, `d:<f64 bits hex>` (raw bits, so NaN
  payloads and -0.0 compare exactly), `x:<bytes hex>`, `u:<UTF-16 hex>`, and bare marker words (`in`/`out`).
  API: `mc_golden::load(name) -> Vec<Record>` (`Record::op`, `v(n)`, `bytes(n)`, `units(n)`, `section(word)`,
  `tokens_between`), `Lines::open(name)` (streaming; reads `<name>.gz` when the plain file is absent), `TickStream`
  (a reader thread that parses tick-bucketed soak goldens ahead while the test runs), `path(name)`.
  Lookup order: `oracle/golden-overlay/` of the checkout, then the shared `oracle/golden/` at the repo root.

## 11. How to add something

### 11.1 A new gameplay extension (the default lane; `docs/ref/WORKFLOW.md`, CLAUDE.md rule 3)

1. Registry row in `crates/mc-settings/src/registry.rs` (key, default, `.integrated("<key>")` single-player twin, hint,
   page). The user decides the default. See `../EXTENSIONS.md`.
2. Pure rules and config in a new `crates/mc-core/src/<name>_ext/` (no world access, no I/O, unit tests next to it).
   Versioned save format if it saves anything.
3. World side as `impl World` in `crates/mc-core/src/world/<name>.rs`; register `mod <name>;` in `world.rs`. Add an
   `Option<Box<...>>` (or a plain flag) field on `World` that is `None`/off in `World::new`; every entry point starts with
   the switch test. Hook into `tick_server`/`tick_entities` only after the vanilla step it follows; draw from your own Random.
4. Host wiring: `mc-server` reads the setting and sets the field (see `Server::set_mob_difficulty`, `vox_net.rs`, `mob_caps`
   at `lib.rs`); tell clients over a negotiated `MCRS|*` channel if they must predict (`./server-and-net.md`).
5. Fallbacks: any new block/item/entity/block entity needs its row in `fallback.rs` and its id range recorded (section 6).
6. Tests of the extension's own behaviour (`world/<name>_tests.rs` or `tests/<name>.rs`) plus a test that the off state is
   identical to vanilla. Record non-obvious decisions in `docs/decisions/pending/<slug>.md` and the user's choices in the
   extension's design doc under `docs/extensions/`.
7. `python -I tools/scripts/preland.py --quick`, then the coordinator lands it with `land.py`.

### 11.2 A new block (extension)

1. Pick a free id above 173 (check section 6 and `crates/mc-backports/src/ids.rs`); add it to the backports ids or your
   extension's id module.
2. Add its `BlockProps` in the extension's table (`bp_ext/blocks.rs` is the model) and make `block::registered_slow` ask it
   (the chain is in `block.rs`).
3. Add behaviour (tick, neighbour change, use) as match arms in the world files, tested; keep `REMOVABLE`/`PLACEABLE`
   untouched (they are vanilla ids).
4. Fallback row (`fallback.rs` `BLOCKS`), recipe if any (`bp_ext/recipes.rs`), client look in the client crate.

### 11.3 Porting a vanilla slice (parity lane; only when a mismatch with vanilla is found)

Follow `docs/ref/PARITY.md`: write or extend the oracle probe and golden first, port statement by statement with
`wrapping_*` and Java order, add `tests/oracle_<name>.rs` reading `mc_golden::load(...)`, panic ("... not ported") for
anything unverified, run `land.py --full`. The `porter` agent exists for this.

### 11.4 A new `mc-jvm` Java behaviour

Add the module in `crates/mc-jvm/src/`, export it in `lib.rs`, record the oracle golden (`javamath2`-style) and add a test
that compares raw bits against it. Never use the platform libm in a code path that must match Java or must match across OSes.

## 11b. Changes after this file was written (2026-11-27, commit `b2b1c6d3b`)

- **Villager audit 1127 (VOXA-FIX)**: one `nearest_record` helper behind `World::vox_record_nearest`; a record no villager maps to with a loaded
  centre chunk gets adults / guards / morale 0 in the daily pass; `vox_guards_by_record` (one entity pass) and `vox_patrols_muster_all` /
  `vox_patrols_dusk_all`; `vox_rt_prune_ids` prunes squad / goto / quota ids. All behind `vox` (`voxa-fix.md`).
- The atomic write helper `mc_core::atomic_io::write_atomic_text` is new (save-fix-d).

## 12. Further reading

| Path | Why |
|---|---|
| `docs/ref/CONVENTIONS.md` | Porting conventions, accepted deviations (read before touching ported code). |
| `docs/ref/PARITY.md`, `docs/ref/ORACLE.md` | The parity lane and how the oracle works (probes run the original jars; goldens). |
| `docs/FIDELITY.md` | Fidelity hazards and per-subsystem status. |
| `docs/NOT_PORTED.md` | Generated list of not-ported panic sites (grep only). |
| `docs/DECISIONS.md` | The D-numbered decisions (D17 HashMap, D24 tables, D28 tree bins, D29/D220/D240 math...). Grep only. |
| `docs/PERF.md`, `docs/SERVER_PERF.md`, `docs/extensions/perf/` | Performance layer and server optimisation rounds. |
| `docs/extensions/villagers/PLAN.md`, `CLERIC-SUMMON.md`, `GUARDS-DESIGN.md`, `PLACES.md`, `ALPHA5.md` | VOX design and build plan. |
| `docs/extensions/dynamic-mob-difficulty-design.md`, `enchanting-rework-design.md`, `mob-caps-and-spawn-light.md` | The other gameplay extensions. |
| `docs/extensions/ragdoll/PLAN.md` | Ragdolls (server-simulated, V2 section 9). |
| `docs/extensions/backports/PLAN.md` | Modern-feature backports, ids and strip table. |
| `docs/extensions/worldgen/PLAN.md` | Tall/deep worlds, bands, vertical biomes, blending. See `./worldgen-and-studio.md`. |
| `docs/extensions/fallbacks/SPEC.md` | Rollback safety: stand-ins for every new id. |
| `docs/decisions/pending/item3-mod-system.md` | The planned mod system's constraints on `Entity`, `Block`, `Item`. |
| `docs/decisions/pending/p7-14-relight-v2-starlight.md` | The `server-relight` engine. |
