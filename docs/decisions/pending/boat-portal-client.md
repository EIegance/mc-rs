## D-pending: a boat touching a nether portal (the server was done; the client's driven boat panicked)

**What.** `World::move_entity` (portal_ok=false) asserts when a move touches a nether portal. Of its callers only the client's
`boat_client_tick` (boats.rs, the boat the local player drives: `BoatEntity.empty == false`) could reach that assert; the
server's boat (`boat_tick`, pistons' boat arm) already called `move_entity_ex(.., true)` and handled `HazardOp::Portal` in
`boat_move_after` (`onPortalCollision` via `PortalBlock.onEntityCollision`, then `Entity.baseTick`'s portal step: a boat has
no maximum time, so the next tick `changeDimension`s it; a boat with a rider/vehicle is never marked). So an empty boat
drifting into a portal did NOT crash the server; the panic was a game client riding a boat into a portal on a server.

**Fix.** `boat_client_tick` now uses `move_entity_ex(.., true)` and, on a Portal touch, runs `onPortalCollision` the way a
multiplayer client does (`isMultiplayer`: `facing` is not set; with a running cooldown it is renewed to 900, otherwise
`inPortal = true`). Nothing reads either back on a client (the portal step of `baseTick` is `!isMultiplayer && ServerWorld`
only), the end portal needs `!isMultiplayer` too (ignored as before). An empty client boat never calls `Entity.move`
(`setPosition` easing) so it never touches a portal. `move_entity`'s remaining caller is pistons.rs `other` arm (arrows,
thrown, bobbers, ...); its assert message names that.

**Evidence.** `oracle_boatportal` (new variant `boatportal`, `ScenarioBoatportal`): three lanes of a real frame (obsidian +
portal blocks, plane x = const) fed by a water current, an empty boat (leaves for the Nether at tick 62, `nadd`), a boat the
player rides and a boat with a cow on it (stay: rider/vehicle rule). 130 ticks, all packets and the three worlds' entity
state identical. `crates/mc-core/tests/boat_client_portal.rs` (3 tests: sets `inPortal` without `facing`, renews the cooldown,
rider leaves it alone).

**Alternatives.** Piston-moved arrows / thrown entities into a portal: left (needs `lastX` for facing and a per-kind
portal step audit; NOT_PORTED row pistons.rs:510 stays).
