# NP reachability: where vanilla 1.6.4 content can still reach an unported path (audit 2026-11-11)
Method: grep of every non-test `panic!/assert!/unreachable!/expect` in mc-core, mc-server, mc-net and the client net layer, then a
read of each site a content id, entity name, biome id or NBT tag can reach. No cargo. Lines are from `origin/main` cb34f7274.

Containment today (`crates/mc-server/src/crash.rs:1-10`): a panic in a packet handler kicks that player
("Internal server error"); a panic in the tick loop (`bin/mc_serve.rs:411-466`) writes a crash report, saves and EXITS the
server. A tick panic whose trigger is stored in the world (a block entity, a chunk's biomes) repeats at every start: that is
the bat-spawner soft-lock shape. A client panic is a client crash (only a few `catch_unwind` in the client, none around entity ticks).

## Checked and clean
- Spawn eggs: all 24 vanilla eggs have an arm (`world/spawn_eggs.rs:71-98`, dispenser `dispense.rs:124`); other metadata is a no-op.
- Items: every vanilla id is in `item_table.rs`; `/give` refuses unregistered ids (`commands/player.rs:275`); right-click: the ids
  outside `use_not_ported` (`mining.rs:2475`) are all handled earlier (`interact.rs:575-682`; I recomputed the 10-id difference).
- `/summon` answers unknown names with text (`world/summon.rs:211+`); unported entities stay opaque on load (`entity_nbt.rs:1504`);
  custom structures/schematics refuse or count unknown blocks (`structure/custom.rs:93`, `schematic_sponge.rs:58-79`).
- Bat spawner fixed by 35607ce03; `mob_spawner.rs:228-239` logs once and skips.

## Ranked reachable gaps

### 1. Client crashes when a lit TNT overlaps a nether portal block
- What: `client_tnt_tick` moves the TNT with `portal_ok = false` (`world/client_ticks.rs:82`); `block_collision_at` pushes
  `HazardOp::Portal` for block 90 unconditionally (`world/entities.rs:2250`); `move_entity_ex` then asserts
  (`entities.rs:1229`, "a piston-moved entity ... touching a nether portal is not ported"). Called per tick from
  `client/src/net_client/entities.rs:1556`.
- How reached: any primed TNT (hand-lit next to a portal frame, TNT cannon, dispenser, blast) whose box enters a portal cell.
  Portals have no collision, so the TNT falls through. Singleplayer too (the in-process client ticks it).
- Effect: client panic = game crash; server unaffected (server TNT passes `true`, `explosion.rs:50`). The same assert also guards
  piston-moved kinds, which all pass `true` today, so only the client TNT path is live.
- Fix: log-and-skip. Pass `true` at `client_ticks.rs:82` and ignore the Portal op (vanilla TNT never calls `tickPortal`).
  Confidence 85 % (static read; no test places TNT in a portal).

### 2. Natural creature spawning panics for a biome id above 22 that the config no longer defines
- What: `spawn_entries` -> `populate::creature_entries` panics for any biome id outside 0..=22 (`populate.rs:214`). The
  custom-biome routes (`band_spawn_entries`, `surface_spawn_entries`, `world/spawner.rs:513-526,543-547`) only help while
  `source.config.band_biome(id)` still finds the definition. `creature_entries_in` (population) falls back to plains
  (`populate.rs:231`) but the live spawner does not. `BiomeConfig::decorator` panics the same way (`mc-worldgen-config/src/types.rs:181`).
- How reached: a world generated with a custom surface biome, then the worldgen config edited/removed/swapped in Studio, or a
  world copied to a server with another config; then any player near those columns. Also any stray biome id (e.g. 255) in a
  chunk's biome array if one is ever stored. Not reachable in an untouched vanilla-config world.
- Effect: tick panic -> server exit, repeats on every start while the chunk is near a player (soft-lock).
- Fix: log-and-skip: make `creature_entries` return the plains list for unknown ids (as `creature_entries_in` already does) and
  give `decorator` a plains fallback. Confidence 60 % (path read; not run).

### 3. Spawner entry that carries `Riding` or does not read back
- What: `assert!(!props.contains("Riding"))` at `world/mob_spawner.rs:356`; `panic!` when `read_entity` fails at `:369`.
- How reached: a spawner whose `SpawnPotentials`/`SpawnData` properties hold a `Riding` compound, or a wrong-typed tag. No
  vanilla generator writes these (np9 note), but `/setblock` with NBT (`commands/mod.rs:534`), Studio/Sponge imports and
  edited saves can place one. A spawner minecart with such NBT too.
- Effect: tick panic with a player within the spawner's range; block entity persists, so the crash repeats (same shape as the bat bug).
- Fix: log-and-skip (spawn without the mount, or skip the spawn and keep the delay as `:228-239` does). Confidence 80 % that it
  panics; reach low (operator or edited data only).

### 4. Crafted NBT that vanilla also crashes on, stored in the world
- Sites: `item_attrs.rs:38-78` (AttributeModifiers, "a CrashException in the original"), `anvil.rs:117-221` and `enchant.rs:305-329`
  (malformed ench tags), `world/effects.rs:41` (saved effect id outside 1..23), `anvil.rs:27/31`, `item.rs:71/76` (unregistered item id).
- How reached: `/summon` with `Equipment` tags, `/give` is checked but chest/inventory contents come from saves and imports.
  Vanilla throws too (NP0 rule D1), so this is parity, but the port turns it into a tick panic and, being stored, a restart loop.
- Fix: keep for parity, or block the source (validate tags in `summon_entity` and import paths). Confidence 70 %; reach low.

### 5. Spawner of a snow golem spawns nothing (silent no-op)
- `mob_spawner.rs:79` lists "SnowMan" as unported, but `MobKind::SnowGolem` exists (`entity.rs:1773`) and `entity_nbt.rs:1165-1169`
  reads/writes "SnowMan". `mob_kind_of_name` (`mob_spawner.rs:44-68`) lacks the arm. Reached only by a crafted spawner (no egg exists).
  Effect: no-op plus one log line. Fix: port (one arm). Confidence 90 %.

### 6. A throwable's/arrow's thrower forgotten after 16384 removals
- `removed_positions` is capped (`world/entities.rs:123-126`); `thrown_damage_entity` and `arrow_attacker` panic when a thrower or
  shooter is in neither the map, the ghosts nor that table (`projectiles.rs:320,345,495,995`, `potions.rs:143`, `explosion.rs:411,479`).
- How reached: needs >16k entity removals (item/orb/arrow farms) between a shot and its impact. Arrows in flight live seconds, so this
  is rare; long-lived holders (a wolf's owner is by name, a golem's village aggressor 300 ticks) look safe.
- Effect: tick panic. Fix: log-and-skip (use the projectile's own position). Confidence 35 %; reach very low.
### 7. Parity/tripwire sites, not worth fixing now
- `world/maps.rs:362`: map zoom recipe on a client without the map's data (NPE in vanilla too); client crash, low reach.
- `use_not_ported` (`mining.rs:2475`) is an allow-list: a NEW item id >= 256 from an extension, not listed, panics on right-click
  in air (`interact.rs:685`). Safe today (custom ids 2400-2419 listed); add a registry test.
- `dimension.rs:339` unreachable kinds never tick portals in vanilla either (np7 holds). `mob_spawner.rs:74-82` names skip silently.
## Recommendation
Do 1 and 2 first (one-line log-and-skip each, a unit test each); 3 with the bat fix's pattern; 5 is a free port; leave 4, 6, 7.
The kept-list reasons were proven against 1.6.4 content only, not the port's own extensions (worldgen configs, backports, Studio
imports, `/setblock` NBT): flag any assert reached from `spawner_tick`, `move_entity_ex` or `spawn_entries` in np_triage.
