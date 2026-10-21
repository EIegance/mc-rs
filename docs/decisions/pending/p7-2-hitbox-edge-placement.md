## D-pending: P7-2 - placing a block on the edge of the own hitbox: client identical to the original, not reproduced

**What.** Playtest 7 (server playtest) reported that a block placed right on the edge of the player's own hitbox makes the Rust client
"react weird" (input frozen / stuck, vanilla fine). Compared tick for tick with the ORIGINAL client (`tools/scripts/check_p8_6_inside.py`,
the P8-6 harness: scripted keys / angles / use button, both clients on their own integrated server, same world). New case family
`edge_*` (`edge_cases()`): a stone into the cell beside the player's at feet height (crosshair on the floor beyond, pitch 60), the box's
edge 0.29 / 0.30 / 0.31 (and 0.3000001 / 0.2999999) from the cell's face, east and west, standing, jumping, sneaking and walking at it.

**Result.** 12 cases run (e29 e30 e31 e30s e30l e31j e29j e31f e29s w29 w31 w31j; the other 28 are generated but not captured):
every one 33 ticks, 0 body differences (x y z minY ground velocity yaw pitch), 0 block-column / held-stack differences. The original
shows the vanilla rule the port already has: `BlockItem.onPlace` (client, `canPlace(..., entity = null)`) refuses at 0.30 and 0.29 (the
float half-width 0.3F is 1.2e-8 past the face; nothing is sent, stack stays 1x64), places at 0.31 (stack 64 -> 62 / 61 while jumping), and
`useOn` (entity = player) then places on the client world at once. So the client side of the report is not reproduced.

**Reading of the rest (no divergence found).** Server: `ServerPlayNetworkHandler.handlePlayerMove` (contract 0.0625 pre/post collision
check, "moved wrongly" 0.0625) is ported line by line in `mc-server/src/handler.rs`; the server's `BlockItem.useOn` ignores the placer (oracle
`placeinside`); the client's teleport echo (`handlePlayerMove`) matches. A vanilla race that stays: a late server answer to click 1 re-sends
the neighbour cell, which can erase the client's prediction from click 2 (the original does the same).

**Open.** If it still happens in a server session: capture the client log around it (`MC_TRACE_P86=1` prints the body per tick; the
server's "moved wrongly" / teleport lines) - a setback loop (server teleport, `teleported` false until the echo) would look like frozen
input. Not tested here: real network lag with the harness (both clients ran on loopback integrated servers).

**Dedicated server + latency (2026-10-21).** tools/scripts/check_p7_2_net.py: mc_serve on loopback behind latency_proxy.py (0 / 100 / 150 ms
each way, 5 ms jitter), the same edge_* inputs played by the ORIGINAL client (tools/screens/NetShot.java, hidden desktop via bgproc) and
by the Rust client; the server prints each packet-13 setback and "moved wrongly" with MC_TRACE_MOVE=1 (diagnostic only). e31 / e31j /
e31f x 3 delays x 2 clients: 0 setbacks, 0 moved wrongly, 0 position jumps, no frozen stretch, the same final position and held stack in
both clients (the block stops the walker at x 256.7 in both). A prediction followed by a server resync (the held stack goes back up once,
at 100 / 150 ms) happens in both clients (the vanilla race above). One run differs by that single transient (e31j, 150 ms: original up 1,
Rust 0) = timing. A first pass showed the Rust client walking through the block and setbacks: harness artefact (its script began before the
give arrived, an empty hand places nothing); the script now waits for the item. Result: both clients behave the same under latency.
