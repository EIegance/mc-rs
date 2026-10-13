# D156 brief: the Nether, part I (design only - from the porter's research, nothing implemented yet)

## Vanilla facts (checked in the reference)
- `MinecraftServer.tickWorlds` ticks worlds 0, -1, 1 every tick (the End too, empty). Only the overworld's spawn area is prepared at start-up; the Nether has no chunks until a player arrives.
- Nether / End are `ReadOnlyServerWorld`: time, time of day, rain and game rules come from the overworld's `WorldData`; their `setTime` is a no-op. Copy `time` / `day_time` from the overworld before each Nether tick. The world-time packet goes per dimension (`playerManager.sendPacket(pkt, dimension)`).
- `PortalForcer` has its own Random seeded with the world seed. `getMaxNetherPortalTime` 80 (0 if invulnerable); portal cooldown 10 for players, 900 otherwise; `changeDimension` increments ENTER_THE_NETHER.
- `PlayerManager.changeDimension` moves the same player object (not a respawn): Respawn packet, `removeEntityNow`, `onChangedDimension` (chunk map + tracker), teleport, `sendWorldInfo`, `sendPlayerInfo`, effect packets.
- Coordinates: x / z divided by 8 when leaving dimension -1, multiplied by 8 when leaving 0, then clamped.
- The Nether's `World.random` is unseeded in vanilla; ServerProbe pins it with `setSeed` (`netherrandom`). Nether construction exists: `World::new(false)` + `yeets_water` + `ChunkSource::new_nether(seed)` (see `oracle_nether.rs`).

## Port facts
- `Server` holds one `World`; `Net` lives in `world.hooks` with one `chunk_map` / `entity_map`; many `Net` methods assume the player's entity is in that world. `world.players` / `player_ids` are indexed by `Net.players` index only at chunk_map.rs:306, lib.rs:379, respawn.rs:48 (switch to an eid lookup).
- Per-`World` statics that vanilla shares across worlds and that would need syncing: `next_network_id`, `entity_randoms`, `math_random`, `item_serial`, `tnt_serial`, `container_randoms`, `block_bounds`.
- Missing on `EntityBase`: `in_portal`, `portal_time`, `facing` (`portal_cooldown`, `dimension` exist). A `HazardOp::Portal` raised from `check_block_collisions` fits.

## Proposed structure
`Server.world` stays the overworld, plus `nether: Option<World>`; one `Net` with `ServerPlayer.dim`; swap the per-dimension `chunk_map` / `entity_map` and the statics in and out around each Nether operation; dispatch each player's handler tick to its dimension's world; tick order overworld, Nether, connections, ping. The overworld path stays byte-identical when nobody travels.

## Main hazard
Vanilla calls `changeDimension` inside `Entity.baseTick`, inside `handlePlayerMove` via `tickPlayer`: the rest of that tick (suffocation, water, movement, hunger, the handler tail) runs in the NEW world. Plan: hoist a portal step to just before `player_tick_player` in `server_tick_player` (in `Net`, where both worlds are reachable); equivalent when the player is not eating / sleeping (panic then); keep `lastYaw` from before the transfer.

## Oracle plan
`ScenarioPortal.java` (no second player at first): tick 2 a floor and an x-axis obsidian frame (no corners) at z = pz+3, flint and steel in slot 0; ~15 use packet on the bottom obsidian's top face; walk in at ~0.25 / tick, stand 90 ticks; detect arrival by `c.p.dimension`, answer the teleport, walk out >= 10 ticks (cooldown), back in, wait 80+. Pin the Nether world at tick 1 (`random` seed, `randomTickLCG`, `ambientSoundCooldown`, ItemPinner / AttrRecorder listeners); record Nether entity state as `nestate` lines. Suite `players 400 <name>`, spawn-monsters false at first. Keep it under 890 ticks (the autosave non-determinism).

## Order for the restart
1. Portal blocks in mc-core (`create` / `neighborChanged` / `tick`, the collision op, the base-tick timer). 2. Two-world `Server` + `dim` plumbing. 3. Transfer + `PortalForcer`. 4. Zombie pigmen. 5. Scenario, capture, test; the DIM-1 save check with the original server.
