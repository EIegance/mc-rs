## D-pending: Q2 - a player changing dimension on a live server (client world switch, credits, EmptyChunk)

**What.** Playtest 2026-10-17 reported four failures when a player changes dimension on a live server (mc_serve and the integrated
server). Cause per case, found with a real server stepped against the real `Remote` (the client's connection layer) and a scripted
client that follows the original's packet rules (`crates/mc-server/tests/player_dimension_live.rs`,
`crates/client/src/net_client/mod.rs` tests `a_nether_portal_lands_the_chunks_in_the_new_world`,
`the_end_its_exit_credits_and_a_death_there_land_the_chunks_in_the_right_world`):

1. **Vanilla client changes dimension, server crashes.** Not reproduced. The server side of every path the client can take is clean
   against a client that follows the original's rules: portal there and back, the End's entrance, the exit portal and the respawn, a
   death in the End (all in `player_dimension_live.rs`), and 12 stretches of 150 ticks of play in the Nether with monsters on (the
   crash of the report most likely came from playing there: the Rust client never got that far, see 2). The server packet order of
   these transfers is pinned by the oracle tests `portal`, `endenter`, `enddragon` (exit portal, credits, respawn with `alive`),
   `nethertransfer*`, `death`. Left: any Nether play panic needs the server log; the soak test (`a_player_plays_in_the_nether_after_the_portal`)
   is the place to extend.
2. **Rust client floats in unloaded chunks after a dimension change (cannot move).** `Remote::tick` applied the whole read to the
   world it was given, and `Game` handled the events - the `Respawn` among them, which makes the new `ClientWorld` - after the read. The
   chunk packets that follow the respawn packet in the same read (the server sends them right after, in the same tick) went into the
   world being left and were thrown away with it; the server sends a chunk once. Vanilla handles the packets in order
   (`handlePlayerRespawn` replaces the world on the spot). Fix: `Remote::tick` stops after a respawn packet that changes the dimension
   (`world_switch`), `Game::remote_net_tick` handles the events so far (the world switches) and reads on into the new world. The
   entities of the old world are dropped with it (a new `ClientWorld` has none).
3. **Rust client leaving the End by the exit portal: ghost state.** Game event 4 (`handleGameEvent`: `openScreen(new CreditsScreen())`)
   was ignored. The server had removed the player's entity (`travelToDimension`, dimension 1 -> 1) and waits for `ClientStatus 1`
   from the credits screen; the client never sent it and flew on as a body the server ignores (`handlePlayerMove` returns for a
   player that conquered the End). New `credits.rs` (`CreditsScreen`: `texts/end.txt` + `texts/credits.txt`, the scrolling text, the
   timeout and Escape both send `ClientStatus 1`). The others do get the removal (`the_others_see_a_player_leave_the_end_by_the_exit_portal`).
4. **Dying in the End crashes the Rust client (`chunk 2,2 not loaded`).** The new overworld has no chunk yet when the server's
   teleport puts the body in the spawn chunk (and, with the lost chunks of 2, never got one). `ClientChunkCache.getChunk` answers the
   shared `EmptyChunk` for every missing chunk; the port answered it for some reads only (block, metadata, height, biome, sky access).
   `World::loaded` / `loaded_mut` of a world with `empty_for_missing` now answer an `EmptyChunk` (a fresh one per mutable use: it stores
   nothing), so no read or write of an unloaded chunk panics on the client. Test: `client_world_missing.rs`. The exact call site of the
   report was not captured (no log, no display on the VMs); every per-tick call of the body and world was exercised without a chunk.

**Why / alternatives.** The loop in `Game::remote_net_tick` could not be shared with the tests (the connection is inside the game
struct it calls back into); the tests drive the same `Remote` API with the same loop shape (`MiniClient`). A `Game` cannot be built
without a window, so the two places in `Game` (the loop, the credits event) are covered by the compile and by the mutation run only
through the `Remote` side.

**Evidence.** GCP: the 12 new tests pass (`player_dimension_live` x5, `net_client::tests` x2, `remote::tests::a_client_world_without_chunks_ticks_with_the_body_in_it`,
`client_world_missing` x4 incl. the new one); regression `-p mc-server -p mc-core -p client`: 1031 passed, 0 failed; clippy OK.
Mutants (`tests/mutants/q2_player_dimensions.py`, 18, `remote.py mutate -n 2 --vm gcp`): 17 killed, 1 survived - the `while` of
`Game::remote_net_tick` (a `Game` needs a window; the tests run the same `Remote` API in the same loop shape). The live tests read three
server ticks at once (`run_lagging`): with one tick per read the chunks never shared a read with the respawn packet and the mutant of 2 lived.
