# Mob crowds walk through walls, then snap back - research (2026-11-10)

Vanilla 1.6.4 behaviour, reproduced faithfully by our client; also reported upstream (MC-48444 "mobs appear to move outside
containment (glass, fences) and snap back", closed as a duplicate; MC-249200 / MC-4 family: client positions off the server's).

## Root cause (three parts, all in the client's view of a remote mob)
1. **Quantisation bias puts a wall-pressed mob inside the wall.** The tracker sends `floor(x * 32)` (spawn
   `crates/mc-server/src/tracker.rs:1079`, deltas as i8 sums `tracker.rs:1945-1949`); the client decodes `known / 32`
   (`crates/client/src/net_client/entities.rs:1158-1159`, teleport `:1168-1176`). A mob whose box touches a wall on its -x / -z
   side is shown up to 1/32 block inside it.
2. **The lerp has no collision.** `LivingEntity.lerpPositionAndAngles` (reference `LivingEntity.java:1432`) only stores the
   target; `mobTick` moves 1/steps of the way with `setPosition`. Ours: `entities.rs:127-145` (3 steps) and
   `crates/mc-core/src/world/client_mobs.rs:67-88` (`client_lerp`). A straight 3-tick line between two legal server positions
   cuts fence posts and corners; a client position that drifted (below) is pulled through whatever is in between.
3. **Overlapping boxes do not collide.** After the lerp the client still runs `travel` with the velocity of packet 28
   (`entities.rs:1192-1206`, `client_mobs.rs:195-236`). `Box.calculateX/Y/ZOffset` only clamps a box that is wholly on one
   side of the block box; once (1) or (2) left the mob a hair inside, its crowd-push velocity (the server sends it every
   3 ticks while > 0.02) carries it further in, freely. The next move packet (every 3 ticks) or the 400-tick teleport
   pulls it back: the "snap". Crowds make it common: the server pushes (`pushAwayCollidingEntities` is server-only,
   reference `LivingEntity.java:1397`), so the client sees large velocities against walls and fast-changing targets.

## What Mojang changed (1.9 development)
- **16w06a (protocol 100)**: Entity Relative Move / Look And Relative Move deltas went from i8 in 1/32 block to i16
  `(cur*32 - prev*32) * 128` = 1/4096 block (max 8 blocks per packet instead of 4); Spawn Object / Exp Orb / Global /
  Mob / Player and Entity Teleport positions went from fixed-point i32 to f64 (wiki.vg Protocol_History).
- I found no evidence that 1.9 added collision to the client lerp (later versions still `setPos` the lerp step);
  not verified in the 1.9 code. The precision change removes most of part (1); parts (2) and (3) remain upstream.

## Proposed fix (extension `entity_net_smooth`, client + server, SP switch too; default: user decides)
- **Protocol (COMPAT 26 -> 27, `crates/mc-update/src/lib.rs:34`)**: with the setting on, the tracker sends 1/4096 i16
  deltas and f64 absolute positions (new packet ids or a versioned flag on ours); off = the vanilla 1/32 bytes, so the
  parity goldens (packet bytes) stay identical. Both sides must agree (handshake field).
- **Client lerp with collision** (`client_lerp`, players' and bats' paths too): move each lerp step with the entity's
  own `move` (collision, step height) instead of `setPosition`; the final step (steps == 1) still sets the exact server
  position, so no drift accumulates and a genuinely moved mob (piston, teleport) still arrives.
- **No travel into blocks**: before the client `travel` of a remote mob, if its box (contracted 1e-7) already intersects
  block collision boxes, drop the velocity components that point deeper (or skip `travel` that tick).

## Risks
- Client world lagging a block change (door just opened, block broken): collision against a stale block holds the
  mob back until the last lerp step snaps it - a small, rarer snap.
- Step-up on stairs/slabs during the lerp; horses/spiders (climb) and the dragon (own lerp) excluded or handled.
- Cost: one collision query per remote mob per lerp tick (already done once by `travel`): measure in a 200-mob crowd.
- Off must stay byte-identical (parity goldens, `land.py --full`).

## Test
Client unit test: a remote zombie pressed against a stone wall at -x (box min_x == wall max_x), server-encoded with
`floor`, velocity packet (-0.1, 0, 0) and move packets every 3 ticks for 30 ticks. Off: the box penetrates the wall by
> 1/32 between packets (vanilla). On: penetration <= 1e-6 every tick and the position equals the server's after each
final lerp step. Second case: two targets around a fence post (corner cut) - on, no tick intersects the post.
