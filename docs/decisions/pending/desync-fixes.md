# desync-fixes (2026-11-11): what was fixed from desync-audit.md, and what was left

Fixed (each its own commit, with tests):
1. Modern boats: the server's cap of 3 driver moves per tick is now a token bucket (3 a tick, 15 in store, `bp_ext/boats.rs` `MOVE_REFILL`,
   `MOVE_CREDIT_CAP`), so a client hitch burst (up to 10 ticks) is taken whole. A refused move is answered on `MCRS|Vehicle` (server -> client,
   the same payload: the server's boat); the client takes it at any distance (`Entities::vehicle_correction`). No client-side change of
   `CLIENT_KEEPS`. Decision: the step limit stays `MAX_STEP_H` from the server's boat per move (a burst is accepted move by move, so the
   steps stay small); no "ticks since last move" scaling.
2. Deep arrivals: client-only. For up to 100 ticks after the first position packet of a login / respawn / dimension change the body is held (no
   gravity, no walking, no movement packet) while it is outside 0..256 and the world has no bounds for that height or its column has no band
   sections yet (`game/arrival_hold.rs`). Not done on the server: bounds with the login are impossible (the client registers `MCRS|Proto2`
   after the Login packet), and the server's window pass already sends the player's own column in the tick its core chunk goes out. The
   arrival is therefore held about 2 round trips instead of falling and being set back. Decision: the 100-tick limit keeps a server without
   bands from freezing a body that is below y 0 (void fall) for ever.
3. `BandLight` no longer puts out the client's own newer torches: the client keeps its last 64 band-row relights (6 s) and relights them
   after the snapshot (`World::relight_recent_band_edits`; only in multiplayer worlds with bands).
6. The client prediction uses up the held minecart (`bp_cart_stacking`, on a cart over a rail) and the lead (`bp_leads`, a boat), and a
   holder's click unties the boat. Shears on a boat are not predicted (the slot sync corrects).
7. Stonecutter: the server answers a dropped (unsynced) or refused choice with its chosen cut as menu data 0; the client takes it.

Left (not small, or not a bug fix):
- 4. Whole-section resends (band overflow of more than 63 changes, `server-relight`): needs a light-only packet for core sections or a change
  stamp; rare.
- 5. Block-change sequence ack (1.19): a new extension with its own setting.
- 8. Far-ring chunks colliding with the client's stale copy: needs a collision hook in `World` for far chunks (hot path); the arrival hold covers
  the Deep case of the same set-backs.
- The hopper-shape and wall-snap fixes belong to other agents.
