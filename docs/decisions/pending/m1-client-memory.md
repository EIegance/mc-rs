## D-pending: The client's memory growth (~45 MB/min in the soak): render sections of columns that left the window and the loaded area (slice M1)

**What.** Slice 1.6's 34 min soak (teleports 100-4000 blocks, 2 LAN bots) took the client process from 260 MB to 1.85 GB. Reproduced with the same script
(`soak_integrated.py`; 8 min: 251 -> 589 MB; 25 min: 264 -> 785 MB, +25 MB/min while the bots teleport). Found with counters behind `MC_MEMSTAT=1`
(`mc_core::memstat`: every 600 ticks the sizes of the world's / server's / client's collections, and the live heap with the client's or `mc_serve`'s `memstat`
feature = a counting global allocator): the Rust heap stayed at 100-220 MB and followed the loaded chunks; the growth was outside it: **GL display lists**
(`WorldRenderer.sections`: 371 -> 3215 lists in 8 min, ~100 KB of driver memory each) and the **dirty queue** (`MeshQueue.cols/state`: 575 -> 2876 columns, 441 loaded).

**Cause.** The port keys render chunks by absolute position (`mesh_queue.rs` header: "the whole loaded area is kept compiled, no aliasing") and never forgot one.
After a teleport the old columns are unloaded (packet 51) and `notify_chunk` marks them dirty, but `take_next` compiles only the single best far section per call,
nearest first, so 16 x 441 old sections sat at the end of the queue for ever, each keeping its display lists. Vanilla has no such state: its render chunks are the
window's slots (`WorldRenderer.chunks`) and `sortChunks` gives each slot a new position when the camera jumps.

**Fix.** `Game::prune_render_window` (every 20 ticks, a world with a known window): a column that is neither loaded in the client world nor one of the window's slots
(`WorldRenderer::in_window`: the slot origins of the last `sortChunks`; unknown before the first `render_pass` / after a `reload`) loses its display lists
(`drop_outside_window`) and its dirty marks and flags (`MeshQueue::prune_columns`). A column in the window (vanilla compiles it, empty) or a loaded one (a small render
distance leaves loaded chunks outside the window; they come back drawn) is untouched: nothing drawn changes (`screens.py all` 161/161). Also bounded:
`World.removed_positions / removed_names / removed_eyes` (what a goal remembers of a removed entity) grew by every removal for as long as the server ran: 16384, the oldest
quarter forgotten (like `ghosts`: 2048).

**Numbers** (client working set, MB, before -> after): integrated 8 min 251 -> 589 / 218 -> 447; integrated 25 min 264 -> 785 (+25/min) / 260 -> 336..533, no trend (last third ~480
vs ~770); plain multiplayer client in its own process (`--server serve`) 8 min 162 -> 416 rising / 161 -> 284 flat from min 3; 20 min after: perf-layer build 192 -> 333 (min 6) -> 174..185 from min 9,
plain build 160 -> 344 (min 6) -> 128..131 from min 12. `mc_serve` alone: with 2 bots 20 min 82 -> 102 (plain) / 99 -> 124 (perf); with the player's console events 83 -> 175 / 96 -> 290,
stepping with the world (chunks 580 -> 1100, entities 130 -> 550) and flat once it stops growing. The integrated process is client + server: it follows the compiled area (2-3 thousand
lists at most) plus ~0.25 MB per loaded chunk; a 34 min perf-layer run (299 -> 932) is a world that keeps filling with mobs and the bots' 1300 chunks, not a leak - the per-process runs are the clean ones.

**Not the leak (measured)**: server chunks / entities / trackers (unload 100 a tick as vanilla), the region cache (`MAX_OPEN_REGIONS` 256; 22-40 MB after 25-34 min, can reach ~256 files
in a long exploration: left), decoded sounds (10 MB), the sound log (capped 100k), `departed` / `sent` (net_mode), the pipe's queues, the perf layer's pools, particles, client entities.
Left, unbounded but tens of bytes per event: the oracle-observation logs `World.dropped_items / item_spawns / spawned_animals / portal_log`, `player_names`, and the per-entity-id render maps
(`TRACKS`, `SQUIDS`, `FUSES`, `HOVER` in `entity_render.rs`). Unrelated gap the serve runs hit: "using a spawn egg with a menu open or an item in use is not ported" (`interact.rs:640`).

**Evidence.** Tests (GCP): `mesh_queue::tests::pruned_columns_leave_the_dirty_list_and_forget_their_flags`, `render_world::tests::{the_window_is_known_once_the_slots_are_sorted_round_the_camera,
sections_outside_the_window_and_not_loaded_are_dropped}`, `world::entities::add_log_tests::what_is_remembered_of_removed_entities_is_bounded_and_forgets_the_oldest`; mutants
`tests/mutants/m1_client_memory.py` (15 killed). Tooling: `soak_integrated.py --memstat --target-dir D --sample S --work DIR --server serve [--no-client --serve-port N]`.
