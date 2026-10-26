# TRAPDOOR: modern trapdoor placement (`modern-trapdoors` / `modern_trapdoors`, Gameplay page, default off, NextWorld)

User 2026-10-26. Off = vanilla (the existing tests). On, in `World` (mc-core, so server and client prediction share it):

- `can_be_placed(96)`: true for every face, no support needed (the clicked block exists anyway).
- Click on a top face (1): bottom half; on a bottom face (0): top half (bit 3). Direction bits from the player's yaw, hinge toward
  the player (look +z -> bits 1, -x -> 2, -z -> 0, +x -> 3). Side faces: vanilla's metadata (half from the hit height).
- `trapdoor_neighbor_changed`: with the option on it no longer drops when the support block is gone (redstone opening is unchanged).

Decisions
1. Metadata layout is unchanged (bits 0-1 direction, bit 2 open, bit 3 upper half), so worlds stay loadable by 1.6.4. A vanilla server
   or client loading such a world: a trapdoor without a support pops off and drops on its next neighbour update. Not guarded.
2. Floor and ceiling trapdoors reuse the side trapdoor's four hinge directions: the hinge side is chosen, but the block behind a
   floor trapdoor is not a real "support" in vanilla terms; that is the point of the option.
3. Client prediction follows the client's own `modern_trapdoors` option (set on the client world at login), not a server handshake.
   Single-player: client and server share the one option, no ghost block. A remote Rust server with the option off, or a vanilla
   server: the client may briefly show the trapdoor until the server's block update removes it ("server rules win").
   A handshake (like `MCRS|Ench`) was out of scope.
4. Server key `modern-trapdoors` in server.properties (read only when the file has it, never written back, notice when true), like
   `server-relight`; applied to all three dimensions at host start (no live change of a running server).
