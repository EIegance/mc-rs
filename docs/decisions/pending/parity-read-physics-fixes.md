## D-pending: parity reading audit of movement and physics - probes and fixes (2026-11-12)

What: the suspects of `parity-read-physics.md` were probed on the original jars (`oracle/java/server-src/oracle/ScenarioBoatlily.java`
(+2, +3), `ScenarioFlywater`, `ScenarioFallorder`, `ScenarioCartwither`; suites `oracle/suites/world{boatlily,flywater,fallorder,cartwither}.json`;
tests `oracle_boatlily`, `oracle_flywater`, `oracle_fallorder`, `oracle_cartwither`, `mc-core/tests/flying_water_push.rs`).

| # | Suspect | Result |
|---|---------|--------|
| 1 | boats collide with lily pads | CONFIRMED by golden (Rust boats broke on the pads at tick 9/10, vanilla ones pass), FIXED: `block_collisions_into(.., boat_mover)` skips id 111 for a boat mover (`LilyPadBlock.addCollisions`), also `BoatItem`'s placement test |
| 2 | flowing water pushes a flying player | Code confirmed (no `hasLiquidCollision` anywhere). The server probe cannot see it (the original shows no push on its player in a waterfall, flying or not: `pstate` velocity identical in both ports), the client's body has no golden. FIXED from the source: `World.liquid_push_off`, set by `player_check_water` / `player_base_tick` to `abilities.flying`; `apply_liquid_drag` skips the push (and its Vec3d pool draw) like `if (flow.length() > 0 && entity.hasLiquidCollision())`. Unit test only |
| 3 | client gravity before chunks arrive | already fixed on this base (`a_body_in_a_chunk_that_has_not_arrived_sinks_slowly`) |
| 4 | `takeFallDamage` after the block collisions | CONFIRMED by golden (`fallorder` tick 21: a TNT cart's fall blast comes before it touches the wooden plate; Rust pressed the plate first, one scheduled tick more). FIXED: `Entity.move` split into `move_entity_begin` / `move_entity_finish`; `move_boat`, `move_minecart`, `move_falling_block` run the fall (TNT cart blast, rider, anvil) between them. Boat rider + plate case is in the same test (passes); the anvil is not probed |
| 5 | wither boards a pushed cart | probe `cartwither` (summoned wither + cow, two moving carts) identical: no difference found. Not changed |
| 6-8 | BoatItem pick radius, horse rider yaw, `allowFlying` floating exemption | not probed (low, not in regular play) |

Why: parity lane, the original is the oracle. Alternatives: a callback in `move_entity_ex` for the fall (rejected: the cart's blast needs the whole minecart, a borrow conflict).
Evidence: `oracle_boatlily` x3, `oracle_flywater`, `oracle_fallorder`, `oracle_cartwither`, `flying_water_push` x2 pass; `oracle_boatsurf*`, `oracle_boatride` still pass.
