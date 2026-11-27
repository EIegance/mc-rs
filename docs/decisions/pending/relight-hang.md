# RELIGHT-HANG (2026-11-27, coordinator)

Found by the RD 32 LOD flight recheck on the final 0.7.24 code: the integrated server hit the 90 s watchdog 3 times in 90 min
(and 3 times in the overnight soak). All three stacks: `World::light_flush` <- `load_chunk` / `populate_neighbors` <- `get_holder`
<- `player_manager_move`.

Cause: `light_flush` deduplicated the chunks that stay queued with `kept.contains` (a Vec search), so each flush was quadratic in the
waiting (loaded, not yet ready) chunks, and a flush runs at every chunk load. A fast flight leaves thousands of loaded unpopulated
chunks waiting; one player move's loads then took longer than 90 s.

Fix: a HashSet next to `kept` (same order, same result: the first-queued order is kept). Pure speed, no behaviour change.
Proof: the RD 32 LOD flight on the fixed build ran 70 min with no watchdog stop (the unfixed build stopped every ~15 min).
Test: still to write (the first try added chunks with `insert_chunk`, which does not queue them: use `server_relight_queue_loaded`). Queued as RELIGHT-HANG-TEST.
Open: a flush per load is still O(waiting); if a profile ever shows it, flush once per tick instead.
