# MOB-WALL-SNAP: Smooth Mob Movement (`entity_net_smooth` / `entity-net-smooth`), default ON (user 2026-11-11)

Research: `mob-wall-snap-research.md`. Registry row: Gameplay > Multiplayer, NextWorld, integrated key `entity-net-smooth`
(the single-player server reads the client key, same default; dedicated: server.properties, key never added to the file).

## What is built
- Server (`mc-server/src/prec_net.rs`, hook in `tracker.rs`): with the setting on, every move / teleport packet the tracker sends is followed (batched
  per player per tick, after the tracker pass) by one `MCRS|Prec` payload with the residuals `x*32 - sent` (1/2^20 of a 1/32 block) of the entities
  that moved, only for clients that listed the channel in their `REGISTER`. Off / not registered: not a byte differs from vanilla.
- Client: lists the channel when the setting is on; `Entities::precise` replaces the lerp target with `(known + residual)/32`.
  `World::remote_net_smooth` (mc-core `world/net_smooth.rs`): lerp steps (mobs, bats, remote players) are clipped by blocks, the last step is the exact
  server position; a remote mob drops a velocity component pointing deeper into a block its box already overlaps (1e-7 tolerance).
- `mc_update::COMPAT` 27 -> 28 (new channel).

## Decisions (not settled by the research doc)
1. Precision is a side channel with residuals instead of the doc's new packet ids with i16 deltas / f64 positions: vanilla packets stay byte-identical
   (parity goldens, old peers), cost is ~16 bytes per moved entity per 3 ticks plus 20 bytes per payload per tick, and precision is better (2e-8).
2. Spawn packets are not refined (the next move packet, at the latest the forced one every 60 ticks, is); a mob spawned flush against a wall can be
   up to 1/32 inside for that long, but the velocity guard keeps it from going deeper.
3. Steps of more than 2 blocks (teleports) and bodies with a vehicle or rider are placed at once, unclipped. Bobbers, minecarts, boats, items keep
   vanilla lerps (not mobs behind walls).
4. Mid-lerp steps do not climb: a mob stepping up a stair with a lerp that starts below it can be held one or two ticks, then the last step puts it there.
