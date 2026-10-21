## D-pending: SRL-4 vanilla/Rust client compatibility, perf numbers, client relight checkbox removed (`server-relight`)

What:
- `tools/scripts/check_server_relight_clients.py` + `tools/clientprobe/RelightDump.java` + `mc-core/examples/light_dump_check.rs`: the
  original 1.6.4 client's game code (the named jar, same classes as the original; a dumper thread added in front of `Main`) joins
  `mc_serve` (seed 3, view 6) with `server-relight` off / on, is put in creative and teleported 8 x 48 blocks east, stands 40 s, then
  dumps blocks, both light layers and height maps of its 7 x 7 chunks. The example recomputes the light from the client's own blocks
  and heights (`Dense::relight_all`) and compares over the chunks with a complete 3 x 3. The obfuscated original jar itself
  (`--original`) and the Rust client (`mc-client`, MC_NO_FOCUS=1) run the same flight (join, stay in, no exception / panic, clean stop).
  The original client runs only through bgproc.py (hidden desktop).
- Client relight checkbox removed: the launcher's Extensions toggle and the in-game Lighting page row go; the `client_relight` key,
  `GraphicsSettings.client_relight`, `client_light.rs` stay (a fallback for vanilla servers, edited by hand in rust-graphics.txt;
  the launcher still round-trips it). The gfx_rows test lists it among the keys without a row.
- SRL-3's open note (a stored cell stays 1 low after a leaf decay): new trigger in `World::update_height_map` - when a column's
  height really changes (sky worlds) the loaded chunks within 16 blocks of the column are suspect (`relight_suspect_cell`). The
  vanilla column rewrite plus its five `updateSkyLight` passes can leave a cell off with no bail-out, so no T-hook saw it.
  `lightorigin_client_light` now hovers 600 ticks (was 200): 0 wrong stored and 0 wrong received cells. `resend_budget_and_timing`
  tolerates a chunk the game itself rewrote meanwhile (its own packet holds the 20-tick spacing).

Evidence (aws release for tests/bench; the client run on the PC): off: the original client holds 1406 wrong block-light cells in 25
chunks (dark cave / lava lights), on: 0 in 25 chunks; both runs: client stays in, no exception (the offline skin lookup's
UnknownHostException aside), server no panic, `stop` exits 0, Rust client exits 0. Bench `mc-server/tests/srl4_bench.rs`
(`SRL4_BENCH=1`, 3 interleaved rounds, wall ms/tick): crowd mean 38.0 -> 46.7, p95 89.4 -> 101.5, sent 24.7 -> 34.9 MB; edit (4
dig/fill a tick, worst case: each height change queues 9 chunks, the budget of 8 scans + 2 re-seeds saturates) mean 0.96 -> 8.7.

Alternatives: dumping the obfuscated jar (needs an agent with the obfuscation map) - the named jar is the same code; a narrower
trigger radius for the height hook (cheaper, but the stale cell's distance from the column is unproven).
Open: the edit worst case (~8 ms/tick under 240 edits/s) could be cut by scanning the column's own chunk first and its neighbours only
if that scan finds a difference at the border; SRL-5 (singleplayer toggle) not started.
