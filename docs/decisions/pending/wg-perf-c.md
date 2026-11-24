# WG-PERF-C: findings 7-10 of the worldgen perf audit (1123)

Branch `wg-perf-c`. Same seed -> same blocks: every change has an identity test (`tests/wg_perf_c.rs`, `lod_seed/tests.rs`) and a bench that
hashes what both sides make (`WG_PERF_C_BENCH=1`, `tests/wg_perf_c.rs`, `tests/wg_perf_c_biomes.rs`; medians of interleaved rounds plus user-space
instructions, ovh, release, machine load 40-60 so the instruction counts are the number).

## Kept
- **#9** `lod_seed.rs` `column_with`: the light run of a column starts at its highest block (not at the world top). Skipped when the chunk has band
  cells (a cell can give an air row above the ground another biome). L0 chunk, Minstr: vanilla terrain in a 512 world 179.2 -> 171.8,
  wonders-tall 1084.5 -> 1041.7, jagged-peaks-tall 344.2 -> 303.5. Test: slabs equal the walk over every row (`scan_all_rows`) on 7 worlds.
- **#8** `formations.rs` (`formation_verdict`, `water_near`), `custom_features.rs` (`custom_ground`): the ground / water reads evaluate only the density
  rows they read (`density_grid_capped`: the early-out rows for the ground, the rows up to the sea level for the sinkholes' water test). Same values
  (a row reads nothing above it). Not the audit's one-noise-column path: a column from `lod_columns` pays a layer-stack descent each, which for
  `water_near`'s ~200 columns costs more than its 16 grids. Gen of 16 chunks, Minstr: wonders-plus-tall 223.6 -> 188.6 (-16 %), wonders-tall 148.5 -> 139.3,
  wonders-plus 193.8 -> 183.3, wonders 139.8 -> 134.0; the other presets with formations are unchanged (their verdicts are rare). Test: every non-Beta preset + 3
  custom-feature worlds x 2 seeds, blocks / biomes / metadata hashed with `set_full_ground_grids(true)` (the old reads) and without.
- **#10** `RegionSet::cache` on `PosMap` (was SipHash), the Size rule's `cand` as an array. 300 areas of 16 x 16, Minstr: regions presets total
  2555.6 -> 2479.7 (-3 %), wonders 203 -> 191, wonders-plus 290 -> 276; every id hash identical. Wall ms is inside the machine's noise (213 vs 215).
  The biome stage is 5-10 % of a chunk, so this is under 0.5 % of generation: small, kept because it is free of risk.

## Dropped
- **#7** (deep tags): `add_cave_tags` (and so the deep carve) runs only in `generate_stages`; the LOD sampler calls `generate_base`, so it never
  carved the Deep: skipping it there changes nothing (the test found no deep cells to skip). The other half (tags-only carve at overworld generation)
  trades a saved surface-rule pass for a second full carve at every band wake that the 96-entry memo used to serve (a player caving below y 32 wakes
  chunks right after they are made); no shipped preset has a deep carver with a band biome, so there was nothing to measure. Left as is.

## Not done
- #4a / #5 / #6 of the audit were handled in compile-wg-perf (#5 measured no win there).
