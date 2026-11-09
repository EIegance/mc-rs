# deep-audit: the y < 0 / y >= 256 assumption class (user 2026-11-09)

Method: grep sweeps of mc-core (world/, tree*, chunk, light), mc-server (tracker, chunk_map, commands, interact, proto2_net) and the client
(net_client, particles, block renderer, lights) for float-to-int truncations of a y, hard 0 / 255 / 256 / 127 / 128 bounds, `y >= 1`-style
tests, `& 127` samplers, section index maths, byte-encoded y in packets; then the table test `world/deep_audit_tests.rs`: the same scene at
y 64 (vanilla bounds, control) and y -64 (deep & tall), every block / light / entity compared tick by tick.

## Fixed (each inert at vanilla bounds, byte-identical rows >= 0)
- Trees (`tree.rs`, `tree_custom.rs`): `y >= 1` and the `0..top` clear-space test meant NO sapling ever grew below y 1. New `tree::bottom(world)`
  (0 for vanilla bounds). Big oak branch base `(int)(tip - drop)` floors in a world with a Deep.
- Cave ambience (`tick_ambience`): the random cell is `y & 127`, so the dark Deep never played `ambient.cave.cave`. A world with rows below 0 makes
  a second attempt in an awake Deep band (one more LCG draw, only there).
- Boat / cart dismount (`(int) posY`), bat roost / hang cell, ocelot sit cell, zombie-conversion scan: `path_trunc` (floor when rows reach < 0).
- Wither skull trySpawn gate `y >= 2` -> `min_y + 2` (no wither could be built under y 2).
- Client: a mob over Deep rows the server has not sent keeps the y of its packets (gravity over a missing floor, as items / TNT / orbs).
- Client void dust (`depthsuspend`): `nextInt(8) > y` is now over the world's bottom row (every air cell of the 128 Deep rows spawned it).

## Looked at, left (and why)
- TNT: the drop order of a blast follows the Java `HashMap` of block positions (hash includes y), so the number of drops differs between y 64 and
  y -64 by chance; the destroyed set is the same (test compares blocks and mobs only). Vanilla behaviour, not a bug.
- Arrow / bobber / fireball sentinel cell (-1,-1,-1): only matters for an arrow flying INSIDE that one cell (needs the cell solid). Left.
- Event positions `(int) e.y` of world events (bat takeoff, wither, zombie sounds): sound origin one row off at most.
- World events / block updates / sleep / dig / place packets: already v2 packets (`proto2.rs`); tracker uses floor and 1/32 fixed point.
- Commands (`tp`, `setblock`, `fill`, `summon`, `spawnpoint`, `spreadplayers`), pistons, falling blocks, doors, void damage, bed, portals: already
  use the world's rows.
- Worldgen features with `y > 0` / `y >= 1` ground walks (`feature.rs`, ore / lake code): worldgen lane (WG), not reached by play in the Deep.
- Old `relight.rs` (0..256): the vanilla / server-relight path for the core band; the Deep has `light_engine` / `band_light`.
