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
