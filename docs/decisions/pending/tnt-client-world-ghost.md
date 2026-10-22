## D-pending: a client world makes no primed TNT (the TNT that never de-renders)

**What.** `World::tnt_ignite_by` and `tnt_on_exploded` return at once when `is_multiplayer` (vanilla `TntBlock.ignite` /
`onExploded`: `if (!world.isMultiplayer)`; the fuse sound is inside the guard too). The burning-arrow ignition in
`arrow_tick` also checks `!is_multiplayer` (`TntBlock.onEntityCollision`: `entity instanceof ArrowEntity && !world.isMultiplayer`).

**Why (playtest 2026-10-21: an exploded primed TNT stays visible).** The Rust client runs block changes through its own
`World` (predicted placements, packet block changes, neighbour updates). `TntBlock.onAdded` / `neighborChanged`
(`tnt_check`, a powered neighbour: a placed redstone block, torch, lever ...), fire, mining and dispensers all reach
`tnt_ignite`, which had no multiplayer guard, so the CLIENT's world got a primed TNT entity of its own. Nothing ever
ticks or removes entities of that world (`Entities::tick` only runs the packet table), and the second pass of
`render_entities` (`for e in w.entities()`) draws it for good: a motionless TNT at the ignition cell after the real
(server) TNT had exploded and left the table by packet 29 / its fuse. The server's side (tracker removal, packet 29,
the 127-id batches) and the client's table (own fuse, packet 29 first or second) were both fine.

**Evidence.** Unit test `a_client_world_never_primes_a_tnt_entity` (TNT placed next to a redstone block; a redstone block
placed next to TNT) failed before the guard, passes after. Model tests through the integrated server (and a LAN socket
guest, the `mc_serve` path): `an_exploded_primed_tnt_leaves_the_client` (fuses 80/20/5/1/0), `a_chain_of_primed_tnt_leaves_the_client`
(200 TNT block chain: table empty, client blocks = server blocks, client world holds no entity),
`a_socket_guest_sees_primed_tnt_leave`; none of them could reproduce a lingering table entry, which located the bug in the world.

**Alternatives.** Draining or ticking entities of the client world (rejected: vanilla never makes them; the guard is the
original's). Not reproduced and left (similar unguarded `is_multiplayer` spawn paths in other blocks): not audited here.
