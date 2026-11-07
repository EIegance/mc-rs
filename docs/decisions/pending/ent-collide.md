## D-pending: ENT-COLLIDE entity collision / crowd push (core, lossless, no setting)

**Premise checked.** "Every `move()` scans all neighbours" is already not true in this code base, on either side:
- `World::get_collisions_as` only runs its entity part once a boat or minecart was added (`has_vehicles`), and then asks the section
  class index for `BOAT` entries only (a plain mover), so a column with no boat costs one hash lookup. A far boat turned on (probe
  `--far-boat`) costs ~1 % of the farm tick (1.269 vs 1.252 ms, inside noise). Not worth a per-section counter.
- The multiplayer client does not push (`client_mobs` never calls `push_away_colliding`; vanilla: `!isMultiplayer`) and its world holds no
  entity lists (the mobs live in `Entities`), so its collision query never scans entities. Client tick of 120 crammed mobs
  (`client_mob_tick` x 120 + a packet per mob every 4th tick, `ent_collide_client_bench`): 0.06 ms per tick, sealed or open. Nothing to cut.
- What is left on the server is the crowd push (`push_away_colliding`, 12 % of a 120-mob 3x3 tick, 32 % at 300 mobs): n^2 real pairs.

**What was built (lossless).** `World::push_away_fused` (`world/mobs.rs`): scan and push in one walk over the chunk lists, one
`entity_map` lookup per entry instead of two plus a result vector. Taken when no minecart was ever listed (`minecart_listed`, set in
`section_add`, which every add route uses), none is in flight and no spectator exists; otherwise the old code runs. Same visit order, same
class mask, same arithmetic (`push_apart`, shared), same golem Random draw. `World.push_fused = false` (probe `--no-push-fused`) is the A/B
switch. Proof by reading is in the doc comment; `world/push_fused_tests.rs` fuzzes fused against plain on random crowds (mobs, players,
boats, items, carts, rider / vehicle links, golems) across chunk and section borders: velocities bit for bit, dirty flags, riders, the
pusher's Random and attack target.

**Measured (Windows probe, `farm` scene, tick-thread cycles, interleaved rounds, `--digest` file identical on and off).**
120 mobs: 1.277 / 1.284 / 1.290 ms (on) vs 1.286 / 1.291 / 1.379 (off): -1..3 % (small: ~8 ns a pair is near the floor, the cost is
the cache miss on each Entity). 300 mobs, 4 rounds: 2.827 vs 3.077 ms mean, -8 %; push self share 32 % -> 26 %.

**Finding, not changed (parity lane).** `add_loaded_entity_in` (the chunk-load route, `band_load.rs`) does not set `has_vehicles`, so a
boat or cart loaded from a saved chunk does not block movers until a new one is added in that session. Vanilla collides with it. Fixing it
changes behaviour (towards vanilla); left for the parity lane. The fused push does not depend on `has_vehicles`.

**Not lossless, not built: crammed-cell push cap (SPX, default off).** Push only the first K (say 16) overlapping entities of a mob,
or every k-th tick for mobs that have more than K neighbours. Estimated from the profile: push self time 8.8 % of the tick at 120 mobs,
25.7 % at 300; with K = 16 the pair visits fall to ~16/n of today, so ~6 % of the tick saved at 120 and ~20 % at 300. Crammed mobs
would spread slightly differently and farm drops could stack differently; the look in a pen is the same. Needs the user's decision.

**Other cost seen in the farm (not collision, not touched).** `entity_working_copy` + the swap back in `tick_entity_with`: ~10 % of a
120-mob tick (KB-sized `Entity` copies per mob per tick); random-tick `leaves_tick` ~5 %; `block_collisions_list` 4-8 %.

**Status at stop (user needed the PC).** Compiles and passes: `cargo test --release -p mc-core --lib push_fused` (4 tests ok), probe built and A/B run (numbers above, digest equal). First `preland.py --quick --local` failed on an unused import (fixed in fb71935f1); the rerun was killed before finishing, so there is NO `PRELAND OK` yet. The clippy pass of mc-core and the release tests of mc-core / mc-server are unverified after the fix.

**Next steps.** (1) `python -I tools/scripts/preland.py --quick --local` on this branch, expect `PRELAND OK`. (2) Optional: decide the SPX crowd push cap (see above). (3) Optional parity item: `add_loaded_entity_in` does not set `has_vehicles`. (4) Optional next perf target: `entity_working_copy` + swap (~10 percent of a 120-mob tick). No COMPAT bump needed (no packet, id or format change). Not run: client crate tests (the client test build takes over an hour here; the client bench lives in mc-core as `ent_collide_client_bench`, ignored).
