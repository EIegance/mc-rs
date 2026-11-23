# COMPILE-WG-PERF: wg-perf-a + wg-perf-b merged, compiled, measured

Branch `compile-wg-perf`. Same seed -> same blocks: `worldgen_frozen`, the oracle golden tests and every mc-core test pass unchanged (2949 passed);
`lod_seed_bench --preset` hashes of the LOD nodes (levels 0-5, four presets) are identical before and after.

## Decisions
- Merge conflicts (noise.rs, noise_tests.rs, overworld.rs): both sides only added code next to each other, kept both. In `overworld.rs` wg-perf-a had moved the
  column function into `column_density` / `shape_columns`; wg-perf-b's `limit_mix` / masked limit noise was re-applied to `height_map` + `column_density`.
- DROPPED `dba10d82c` (64-slot `BiomeSource::get_biome` area cache): no win measured (structures stage 0.0175-0.0187 ms/chunk before and after on 6 presets).
- Kept: LOD one-column path + sorted visit + L1 children + 4-lane columns (wg-perf-a), lazy limit noise (wg-perf-b), Deep on the worker pool (wg-perf-b).
- Added bench tooling: `lod_seed_bench --preset A,B` (ms/node + node hash), `WORLDGEN_BENCH` takes `;`-separated runs, `descent_tick_span_report` (needs `--features mc-core/perf-layer`).

## Numbers (ovh, release; before = origin/main 0a238c492)
LOD ms/node L2/L3/L4/L5 (chalk-coasts): 62/144/377/505 -> 17/27/18/57. grand-range L5 1083 -> 109. L0/L1 about -5..-10 %.
Terrain noise stage ms/chunk: vanilla 0.253 -> 0.230, grand-range 0.293 -> 0.245, chalk-coasts 0.262 -> 0.217, wonders 0.304 -> 0.280, frontier 0.284 -> 0.257, volcanoes 0.267 -> 0.226.
Full pipeline ms/populated chunk: vanilla 1.62 -> 1.57, grand-range 2.18 -> 2.06, chalk-coasts 1.69 -> 1.70, wonders 3.17 -> 3.30 (noise), frontier 1.77 -> 1.81, volcanoes 1.66 -> 1.67.
Descent below y 32 (7x7 columns, max `band_sweep`): 43 / 12.7 / 16.2 ms inline -> 9.7 / 12.1 / 9.7 ms with the pool.
