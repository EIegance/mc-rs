# LOD F2: the surface sampler writes column planes (slice 7 of PT22-PLAN.md)

Code: `crates/mc-core/src/lod_seed/columns.rs` (planes), `lod_seed.rs` (`Sampler::columns`, `Sampler::tile_biomes`, `SAMPLER_VERSION` 8 -> 9),
`lod_seed/forest.rs` (`Canopy::tops` / `bottoms`), `overworld.rs` (`lod_tiles`), `mc-lod/src/section.rs` (`Section::with_seed_columns`). No setting (an
internal part of the far seed; `Sampler::columns` / `tile_biomes` are test and bench switches, on in play).

Decisions the plan left open:
- **Voxels stay.** A far node (level >= 3) still holds the voxels and fill plane it held (byte-identical; tested) and gets the plane beside them, so the build
  without F3 draws what it drew. F3 switches the drawing to the plane; dropping the far voxels then is a later slice.
- **Segments.** Ground `[0, g + 1]` with the surface block (the snow layer in a cold biome, as the voxels have it), water `[g + 1, s + 1]` (ice: its own 1-block
  segment on top of the water), leaves over the ground or, where a tree leans over a shore, over the water (`bottom = max(leaf bottom, s + 1)`). Rows cut the runs; a
  cut top has sky 15. Water tops are whole blocks (the voxels' 8/9 drop is not in the plane).
- **Canopy.** Levels >= 4: the forest statistics' exact leaf top (`g + tops[q]`), bottom on the ground. Level 3 (the voxels hold rasterized real trees): the same
  trees' highest / lowest leaf block per column. State = leaves block, fill quartile and type of the top voxel (as the mips' leaf voxels).
- **Heights are the terrain stage's.** Plane ground = `corner_tops` + 1 at the column's middle block (always a density-cell column), the same number the voxel
  seed used. The real chunk is one block lower in the rare column whose surface rule opens the top (1.6.4 `genTerrainBlocks`: surface noise <= 0 puts air where the stone's
  top was; seen in the amplified world). The test allows exactly that difference and requires >= 90 % columns exact; making the sampler draw the chunk's `Random`
  per column is not a "cheap" sample.
- **Speed: 10x is not reachable with exact heights.** Measured (VM, same nodes interleaved, forests on): a level-4 node costs ~31 ms, 97 % of it the generator's 1024 density
  columns: ~75 % the noise-biome windows (layer stack, a 6 x 6 window a column) + column shape, ~21 % the noise. Voxels + planes add nothing measurable. What was exact and cheap:
  `tile_biomes` cuts the windows from the generator's 4 x 4 chunk tiles shared by the columns (levels <= 4, where columns are <= 4 cells apart; ids are the layers' own, tested equal on every kind
  of world). Level 5+ columns are 8+ cells apart: no sharing, no gain. A/B (VM, 8 nodes interleaved, ms/node, today -> planes + tiles): L3 37.6 -> 14.9 (x2.5), L4 30.7 -> 10.2
  (x3.0), L5 35.9 -> 32.5 (x1.1); a 16-chunk tile measured the same as 4 x 4 (x2.4 / x3.1), so the generator's tile size is untouched. What is left of a level-4 node is the noise. Beyond this only sampling fewer columns (stride + interpolation, not exact) or
  skipping noise octaves would help: user's call if the far fill is still too slow.
- **Stamp.** `SAMPLER_VERSION` 9: caches of seed land rebuild (they rebuild for F1's format 8 anyway). No `COMPAT` change (F1 bumped it).
