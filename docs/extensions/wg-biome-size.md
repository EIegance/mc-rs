# WG-BS: biome size (global and per biome)

User 2026-11-01: make biomes (vanilla and custom) larger or smaller than vanilla.

## Global size
`layers.zoom_count` (Studio: Biomes page, "Biome size (zooms)", 0-10). Vanilla 4, Large Biomes 6. Every +1 doubles the
width of the regions (4x the area). Unchanged by this feature; `LayerConfig::vanilla(LargeBiomes)` is the same stack as
`zoom_count = 6` (test `a_size_of_one_or_no_entry_is_the_vanilla_stack`). No finer global scale: a finer one would need a
non-power-of-two zoom, which the exact 1.6.4 layers do not have; use the per-biome sizes for that.

## Per-biome size
`layers.biome_sizes: [{biome, size}]`, size 0.25 to 4 (1 = default, the entry is left out). Absent / empty = vanilla, and
the list is left out of the content hash while empty, so every old config and pack keeps its hash and loads unchanged
(no format bump: optional field with a default, like `placements`). Pack import remaps the ids.

The size is relative to the global size (a biome of size 2 at global size 6 is twice as wide as its neighbours).
Implemented as `Kind::BiomeSize` in `mc-core/src/biome_layer.rs`, one layer per sized biome, sorted by biome id (the order
in the file does not matter):

* Size above 1 (grow), on the `BiomeInit` grid (256-block cells): cells are grouped into coarse cells `size` wide (any real
  size; widths alternate 2, 3, 2 for 2.5). A coarse cell is the biome iff the pick of its first cell is. So the share of
  the land stays the biome's weight share and the patches get `size` times as wide. A cell that was the biome but whose
  coarse cell is not becomes a neighbouring land biome.
* Size below 1 (shrink), after `m = ceil(log2(1/size))` zooms (m at most `biome_zooms`, so about 0.25 at least): coarse
  cells of `size` original cells; each is the biome with the biome's share of the temperate pick table, else a table pick
  (the cell was the biome) or unchanged. All seeded by the coarse cell, so a patch is one piece.
* Ocean, mushroom islands and land next to a snowy (ice plains) cell are never touched.
* Rivers, shores, hills and sub-biomes run after, so they follow the new patches.

Edges stay as ragged as vanilla: the later zooms and smoothing layers still run on the result.

## Studio
Biomes page: a "Size" number next to each weight in the biome table (vanilla biomes); Surface biomes page: the same on
each weighted placement row (custom biomes). The map preview re-renders on change. "Reset page" clears the sizes.

## Decisions
See `docs/decisions/pending/wg-biome-size.md`.
