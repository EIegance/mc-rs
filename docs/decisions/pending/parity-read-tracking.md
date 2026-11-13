# Parity reading audit: server network output - tracking, chunk sending, block updates (2026-11-12, read-only)

Scope: `crates/mc-server/src/{tracker,chunk_map,data,lib,netio}.rs` (every extension off) against `reference/src/server`
`EntityMap`, `TrackedEntity`, `ChunkMap` / `ChunkMap.ChunkHolder`, `ServerPlayerEntity.tick`, `ServerPlayNetworkHandler.tick`,
`PlayerManager.tick`, `RemoteConnection`, the add / move / block packets. No cargo, no oracle run; each item needs a probe
or a test before any fix (parity lane, `docs/ref/PARITY.md`).

## Suspected mismatches (crashes first)

| # | Rust | Java | What differs | How a player notices | Confidence | Probe |
|---|------|------|--------------|----------------------|------------|-------|
| 1 | `tracker.rs:1979` (`eids` = every `self.players`, all dimensions) -> `maps.rs:476 map_frame_tick` -> `maps.rs:541 map_tick_holder` (`map_nid_of(..).expect("the player of the holder")`) | `TrackedEntity.tick`: the item-frame branch iterates `players` = `this.world.players` (`EntityMap.tick`) | **Crash.** Rust offers a map item frame every server player, including players in another dimension. Their entity id (a per-world id, `maps.rs:515`) is not a player in the frame's world, so `map_nid_of` returns None and the `expect` panics. Without a panic (the id hits a player of this world) the wrong player becomes a holder. Also the holder order follows the server list, not `world.players` | Server crash every 10 ticks once an item frame holding a filled map is in a loaded chunk (spawn chunks: always) while any player is in another dimension | high (code path read end to end; not run) | Rust test first, no oracle needed: 2 players, one in the Nether, a frame with `map_0` in an overworld spawn chunk, tick 20. Fix: filter `eids` by `world.player_ids` like `tracker_update_players` (`tracker.rs:1607`) |
| 2 | `netio.rs:382 write_out_net` (the outbox goes out whole, in order) | `RemoteConnection.pollSendQueue` / `shouldDiscard`: when it polls a packet whose `checkForDuplicates()` is true, it drops that packet if the **first** later packet with the same packet id is `is()`-equal (EntityMove 31/32/33, Teleport, Velocity, HeadAngles, AttachEntity, Equipment (+slot), StatusEffect (+effect), KeepAlive, WorldTime, Health, Xp, PlayerMove, Abilities, SpawnPoint, SelectSlot, BlockMiningProgress) | Not ported. (a) Deterministic-ish: `updatePlayer` queues `AttachEntity(0, vehicle)` and right after it `AttachEntity(1, leash)` for the same id; the writer almost always polls the first one with the second already queued, so vanilla drops the riding attach (`is` compares only the entity id), and so does a leash change in the same tick as a mount. (b) Timing-dependent: a writer more than a tick behind (a slow link, chunk bursts) drops the older of two relative moves of an entity (client position drift until the next teleport), older velocities, keep-alives, time packets; the dropped bytes also count against the 2 MB overflow limit | (a) A leashed animal in a minecart shows unseated to a player who walks into range, for up to 60 ticks (the `ticks % 60` re-attach) in vanilla; seated at once in Rust. (b) Vanilla's mob "ghost offsets" on a lagging link; Rust has none, and sends more bytes | high (code), observable (a) medium, (b) not deterministic | (a) Oracle socket probe: a leashed pig in a minecart, a second player teleports into range; record AttachEntity packets per tick. (b) cannot be pinned by the oracle (writer thread timing); probably record a decision to keep Rust's lossless queue |
| 3 | `tracker.rs:1489-1524` (`tracker_update_player`: attach, leash, equipment, **then** the velocity packet) | `TrackedEntity.updatePlayer`: add packet, data, attributes, **velocity** (`syncVelocity && !(AddMobPacket)`), attach, leash, equipment, sleep, effects | Velocity packet order inside the spawn burst | None in vanilla: only non-living entities get the velocity packet, and none of them rides or is leashed (only the extension `bp_leads` boat leash changes the bytes) | high (code), impact none | Byte-level only: `boats`/`minecart` join golden; a reorder is a one-line move |
| 4 | `tracker.rs:1354` (`startTracking` viewers `.filter(\|&p\| p != 0)`) | `EntityMap.startTracking` -> `updatePlayers(world.players)`, no filter | A player whose network id is 0 (Rust ids start at 0, `world.rs:1241`; the first entity of a fresh empty world) is not offered a new entity at `startTracking`; it gets the spawn at the entity's first tracker tick, later in the same tick | Spawn packet later in the tick than other packets for it (sounds, animations sent in between); no visual effect | medium (code), impact low | Void superflat, no entities, the first player joins; it uses a spawn egg; compare packet order of that tick |

## Read and found matching (no change suggested)
- Tracking ranges / intervals / velocity flags per type (`track_params` vs `EntityMap.onEntityAdded`, the dragon falls to
  `SpawnableEntity` 80/3/true in both), the clamp to `viewDistance * 16 - 16`.
- `TrackedEntity.tick`: the 4-block re-offer, attach every 60 ticks, the frame branch every 10, relative vs teleport (`ticks
  > 0 || arrow`, +-128, `ticksWithoutVehicle > 400`, `riding`), `ticks % 60` forced move, velocity threshold 0.02^2 and the
  zero-velocity case, head angles, `damaged` to all incl. self; `Entity.Size.roundCoordinate` and the default SIZE_2.
- `updatePlayer` range test with the int `lastX / 32`, `isInViewOfPlayer` (holder has the player and the chunk not pending),
  `teleporting`; every add packet (object types and data, fireball acceleration, frame / knot block coords, clamps 3.9).
- `ChunkMap`: holders, the spiral of `trackNewLoadedChunks`, `movePlayer` 8-block threshold, unload packet, the 8000-tick
  full flush, 1 / 2..63 / 64 changes, block entity packets (sign, spawner minus `SpawnPotentials`, command, beacon, skull).
- `ServerPlayerEntity.tick`: removed-entity batches of 127, 5 chunks per tick, block entities then `EntityMap.addPlayer`.
- Keep-alive every 21 handler ticks, `PlayerManager.tick` ping rotation (600), tick order overworld, Nether, End, then
  connections, then the player list.

## Fixed 2026-11-12 (branch worktree-agent-ac00d19e5ba68ecf4)
- Row 1 (crash): the item-frame branch of `tracker_update_entity` now offers the map to `world.player_ids` (the frame's own world, in
  that list's order) and `World::map_frame_tick` skips any id that is not a player of its entity map, so no panic path is left.
  Test: `crates/mc-server/tests/parity_tracker_frames.rs::a_map_frame_ignores_the_players_of_other_dimensions` (alice in the
  overworld, bob in the Nether, a frame with a filled map at the spawn: alice gets map packets, bob none, no panic).
- Row 3: `tracker_update_player` now sends the velocity packet right after the add / data / attributes packets and before attach, leash
  and equipment (as `TrackedEntity.updatePlayer`). Test `the_velocity_packet_comes_before_the_attach_packet` (an item riding an item:
  the only way to see the order without the `bp_leads` extension). No byte change for vanilla entities.
- Row 2 (the send queue dropping superseded entity packets, `RemoteConnection.shouldDiscard`): DEFERRED by the coordinator's
  decision, not changed. Row 4 untouched.
