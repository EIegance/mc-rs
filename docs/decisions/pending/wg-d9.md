# WG-D9: perf + size gates, fuzzers at the band edges (decisions)

- Tools: `tools/scripts/wg_gates.py [size|perf|fuzz|client|all]`; tests `mc-core/tests/wg_d9_size.rs`, `wg_d9_fuzz.rs`, example `mc-core/examples/wg_gates.rs`, client test
  `random_edit_stream` in `net_client/tests/proto2_tests.rs`. Thresholds sit at the top of `wg_gates.rs` (`thresholds`) and `wg_gates.py` (`CLIENT_*_LIMIT`).
- **Gates that need a clock are not tests** (`--check` of `wg_gates`, like `blend_quality`): wall time on the PC is noisy, so a wall-time run uses the best of N rounds and looser
  limits; with `perf_event_open` (Linux, the VMs) the same tool counts user-space instructions and uses the tight limits (not run there yet: the limits are the plan's, the
  wall-time ones were calibrated on this PC). The byte budgets are tests.
- **Bugs the fuzzer found, fixed** (each has a regression test in `wg_d9_fuzz.rs`):
  1. A chunk read from disk with an empty high band lost the light the core band throws up past y 255 (no blob, "loaded" at once, never lit): `reload_saved_chunk` lights it.
  2. `band_light_load` skipped the top row of the world: water or leaves at y 511 read darker after a band reload than after a block change (the open sky above is 15).
  3. `band_light_load`'s "solid section holds no light" shortcut also dropped an emitter (glowstone) inside a stone section: its own cell read 0 after a reload.
  4. (found by the size gate) ore veins reached below y 0 into the deep band, so population generated the deep band of every chunk and stored its top section (+5 % on the
     world): veins never write below y 0, as in vanilla (their draws are unchanged; `place_reference` and `cells_plain` follow). Vanilla-bounds worlds: no change.
- **Not bugs, by design (the fuzzer accounts for them)**: a vanilla light update is skipped when its 17-block area is not loaded (edits near the border of the loaded chunks);
  a band that went to sleep with nothing to store is "loaded" but unlit until something makes it ready (`get_light` reads its approximation); an entity may pass the void line
  for a tick, a mob takes 4-point void hits 10 ticks apart, a falling block drops after 100 ticks outside the world; client sections the server did not send can exist (client
  light writes make empty ones); leaves / cane / crops change their metadata without a packet (flag 4), fluids and landing blocks are a tick behind.
- **Listed, not fixed**: in the 512 ticks after a chunk loads, its border-light passes check the cells next to the band edges through the band engine (`bl_calc`: several hash
  lookups a cell): tall is 1.15-1.25x vanilla there (steady state 1.00-1.04x). A cheap fix would use vanilla's `update_light` while no band is in memory.
  A deep band awake around the player costs 2.1-2.3x the tick (13 x 13 columns: lava lakes' fluid and random ticks); the high band awake over the mostly-empty sky: 1.0x.
- Measured (this PC, release): size, default terrain 10 x 10 chunks: tall = vanilla bounds to the byte (+0.00 %), 0 B of deep blobs; tall mountains +6.2 %; a mined deep section
  494 B compressed (plan: 1-3 KB, a ceiling). Load: 1.0 ms/chunk vanilla and tall, +0.9 ms/chunk to make both bands readable (deep gen + light + high parse).
- Client frame gate: `client` starts `mc_serve` with `worldgen-height=vanilla|tall` (same seed, vanilla terrain) and a Rust client at y 100 turning (MC_BENCH_SPEC), GL by default.
  The first run per variant only makes the world. Measured (GL, 3 rounds, this PC): CPU 0.395 -> 0.403 ms (1.02x), GPU 0.524 -> 0.533 ms (1.02x); limits 1.10x.
- The fuzz default is small (2 seeds x 120 steps, ~6 s); the hunt is `wg_gates.py fuzz --seeds 24 --steps 250` (~2 min); 24 seeds x 250 steps pass.
