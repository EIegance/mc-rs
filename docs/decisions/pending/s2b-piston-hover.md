## D-pending: client piston sounds silent; item bob offset on the entity (S2b)

**What.** Two client leftovers from S2 and Q13b.
1. A piston's block event on a client (packet 54, `WorldClient`'s `addBlockEvent` -> `PistonBaseBlock.onBlockEventReceived`)
   made its sound twice: once from the client's own 6-argument `World.playSound(x, y, z, "tile.piston.out" / "tile.piston.in")`
   (`pistons.rs` `piston_do_event`, heard through `entity_notify` -> `World.heard`) and once from the server's packet 62.
   Vanilla's 6-argument call only reaches the client's empty listener (`WorldRenderer.playSound`, World.java:934), so the client
   path is now silent. `piston_sound` gates the `EntityEvent::Sound` on `quiet_neighbors`, the flag that already marks a client's
   copy of a block event or block-entity tick (`client_block_event`, `client_tick_block_entities`). The pitch is still drawn first,
   so the random stream is unchanged. Server events (`quiet_neighbors` false) are unchanged.
2. A dropped item's bob offset (`EntityItem.hoverStart`, the `Math.random() * 2PI` of the constructor) was kept in a renderer
   thread-local `HOVER` table keyed by the entity id, with a hash fallback. The client's data-packet rebuild
   (`net_client/entities.rs` `rebuild`) drew a new offset from `Entities.hover` on every packet, so an item's bob changed
   height after each data packet. Now `ItemEntity.hover_start: f32` is the entity's own field: the spawn (packet 23, `add_object`)
   draws it once, a scene line sets it (`scene_entities::pin`), a rebuild copies it. The renderer reads `it.hover_start`; the
   table and `set_hover_start` are gone.

**Why.** Vanilla: a client's copy of a piston makes no sound of its own (the server's packet 62 is heard); an item's bob is set
once in its constructor and never re-rolled. The Rust port re-rolled it per packet, which is observable as a bob jump.

**Alternatives.**
- Gate every 6-argument `playSound` through a new client flag: wider than needed. The piston sites are the only ones that
  reach `entity_notify` from a client block event; `quiet_neighbors` already names that path.
- Draw the bob offset in `ItemEntity::new` on the server too (`Math.random` in the constructor): rejected. The server never reads
  it, and `world.math_random` is a stream the server uses (a new draw would shift it). The client draws at its own spawn.
- Keep the `HOVER` table and key it by a stable id: rejected, the offset belongs to the entity and a table leaks ids.

**Evidence.**
- Unit: `net_client::block_entity_tests::a_client_piston_block_event_is_silent_and_draws_its_pitch_once` (no sound in `heard`,
  one pitch draw), `net_client::entities::tests::a_dropped_items_hover_offset_survives_a_data_rebuild` (spawned in (0, 2PI),
  unchanged over three data packets). Both pass on GCP and on the oracle VM.
- Screens (GPU): `screens.py all ents_items part_item piston_push` -> 0.000 % on all three (`SCREENS OK 3/3`).
- Regression (GCP, release, `-p mc-server -p mc-core -p client`): 1137 passed, 0 failed.
- Clippy: `CLIPPY OK 465dddfe (remote oracle)`. The GCP VM was at 8 GB free (the disk guard refused), so the clippy run used
  the oracle VM; the same checks.
- Mutants: `tests/mutants/s2b_piston_hover.py`, 6 hand-written. Oracle VM (client tests): 4 killed (gate removed, extend pitch
  not drawn, spawn draw removed, rebuild keeps nothing), retract pitch and renderer read survived there. GCP (server piston
  oracles `oracle_pistpush` / `oracle_pistrail`): the retract pitch killed (and the extend pitch); the client-only mutants are
  not reachable there. The renderer mutant (`hover` read as 0.0) is killed by the `ents_items` screen (its scene gives hover
  0.5 .. 4.5), not run as a mutant.

**Not done.** The `Entities.hover` stream is now drawn once per item spawn (a mob or a boat rebuild no longer draws from it);
nothing observable depends on the stream (it is the client's bob, seeded from the clock). `ItemEntity::new` leaves the offset 0.0,
so client items made outside a packet (`pickup_fx.rs`, `vehicle_render.rs`) bob at 0; before this change they had the id 0 (the
`EntityBase` default), whose hash offset is 0, so no visible change.
