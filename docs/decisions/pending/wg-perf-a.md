# WG-PERF-A: LOD seedgen speed (findings 1, 2, 4 of worldgen-perf-audit-1123), code-only, not compiled

Branch `wg-perf-a`. Nothing here changes the LOD data (no `SAMPLER_VERSION` bump, no `COMPAT` bump: no block, item, packet or format change).

## Decisions
- **Sorted visit order** (`Sampler::sample_cols`): key = (distance tile 32x32 chunks, biome tile 4x4 chunks, chunk row, chunk). Each tile of the
  generator's caches (wide biome tiles keep 6, distance tiles keep 6) is built once per node. The output index is unchanged, so order does not matter.
- **One column for every preset** (`OverworldGenerator::lod_columns`): the wide blend window, interior / ocean / river distances, region fields and river
  styles are read for the one column through the same functions the grid uses (`extras`, `Interior::at`, `wide_noise_window`). Only chunk blending and
  Beta regions keep the grid (the brief: "keep the fallback only for Beta regions and blending").
- **Equal to the grid, not bit-for-bit by construction**: a grid column's noise coordinate is `wrap(x0 * f * s) + i * s * f`, a lone column's is
  `wrap((x0 + i) * f * s)`; they can differ in the last float bit. A block only changes if a density lands within about 1e-15 of 0. The test compares the two
  on every preset (`far_heights_equal_the_grid_on_every_preset`). The plain configs already took this path before; they are bit-identical to the old code.
- **Batch of 32 columns** per noise call (`LOD_BATCH`): `air_rows` takes the max over the batch, so a flat column in a batch with a peak evaluates more
  rows than alone (never changes a result: the extra rows are above its own bound). Smaller batch = fewer wasted rows, more idle lanes.
- **L1 reuse** (`Sampler::node_with_children`, `put_children`): only the "L1 first" order (the view asks coarser first within a class). A queued child is
  taken out of the queue and put with the L1 node (counted `made`, no level stats: its time is in the L1 node's). A child that is not queued (not wanted,
  already made, in flight) is left alone. The other order (L0 first, L1 later) still regenerates the 4 children: building L1 from the stored L0
  sections needs a stored-section round trip proof (fill planes, Mixed sections) and was left out.
- Biome from the window (`BiomeSource::block_biome_in`): the Voronoi step over the window's 4 cells (same jitter draws as `voronoi_area`); `None` for the
  Beta-block wrapper and fixed sources, then `get_biomes` as before.

## Not done / for the compile batch
- Compile, clippy and the new tests have not run (code-only). New tests: `far_heights_equal_the_grid_on_every_preset`, `the_block_biome_read_from_a_noise_window_is_the_layers`,
  `far_nodes_take_their_biomes_from_the_density_windows`, `a_level_one_node_hands_over_its_children_and_makes_each_chunk_once`,
  `a_level_one_node_puts_the_level_zero_children_the_view_waits_for`, `column_lists_match_one_column_regions_bits`, `perlin_columns_match_get_region`.
- Bench: `MC_LOD_LOG` per-level ms/column on a blend / river preset and vanilla, before / after; `lod_seed_bench` example.
