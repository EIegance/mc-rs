# Deep cave perf (WG-CAVES2 / WG-T3 cost), builder 2026-10-31

Goal: all eight new cave kinds on in the deep band under ~1.5 ms per chunk, output byte-identical. Output is frozen by
`mc-core/tests/deep_cave_perf.rs::deep_cave_output_is_frozen` (hash of 16 chunks, columns + band biome tags, 3 seeds, 28 configs: every kind alone
and with rules + tag, rift variants, a graph recipe, stamps, all eight, all twelve); the table in `tests/data/deep_cave_hashes.txt` was taken from the
code before this work and passes before and after. `deep_cave_cost` prints the cost (thread CPU time, best of 4 sweeps over 64 chunks).

What changed (none of it changes a byte):
1. **Field kinds** (`extra_carvers/fields.rs`): the lattice corners of each noise are hashed once per chunk (`LatBox`, a lookup outside the box
   hashes as before) instead of 8 times per grid point; the warp's three noises share their cell; the per-block trilinear step shares the y / z
   lerps of a row (same operations on the same values); a row whose bounds are all below zero is skipped and one whose bounds are above it is
   hollowed without working out its blocks (the cell and row bounds use the existing 1e-4 margin, 1e-3 on the hollow side); `run_grid` is generic
   over the cell callback (no dyn call per block). The graph recipe uses the same `grid_noise`.
2. **Surface rules** (`rules.rs`): a flag per block instead of a pushed, sorted, deduplicated index list; chance hash with the rule's first round
   precomputed and tested before the patch noise (independent tests); a table for `solid`; the zero-skipping scan.
3. **Tags**: `cell_tags` needs only the cells, so the rules are not applied in that pass (`carve_extras_tags_only`).
4. **Carve memo** (`deep_gen.rs`): a config with a band-biome carver is carved twice per new chunk (the core generator asks for the tags, the band
   load for the column, on different `DeepGenerator`s). A process-wide memo (96 entries, oldest dropped, keyed by a hash of seed + bottom + config)
   hands the first carve to the second caller. Entries are exactly what the carve would make again, so output never depends on it
   (`the_carve_memo_changes_nothing`: both orders, repeated calls, two instances); `with_memo(false)` turns it off. A `Carved` entry is 32 KiB, so
   at most ~3 MiB is held, and only by configs that name a band biome.
5. **Ore veins** that cannot reach the chunk (their line plus the widest ellipsoid misses it) only make their draws.

Decisions: the memo is the one piece of shared state in an otherwise pure generator; if it is unwanted, drop `Kept::Carved` (the tag pass then costs
about 1.1 ms again, rules skipped). Not touched: the vanilla caves / ravines carver (~0.22 ms of the 0.45 ms default column), ore draws, stone mix.
