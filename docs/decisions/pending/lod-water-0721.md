# lod-water-0721 (user playtest 0.7.21, shots 5 and 8: LOD water colour)

Rig: `tools/scripts/lodwater_find.py` (cameras on the bench world over lakes whose water colour changes between biomes) + `lodwater_shots.py` (L / truth / debug views through the LOD look rig).
The water tint per biome was a rig-only hack (`MC_LODWATER_BIOME`, `[4040FF, FFFFFF, 40FFA0, FF9090][biome & 3]` in both renderers; reverted, never in the tip). New debug view `MC_LOD_DEBUG=13`: the clipmap's water tint of the water tops, flat.

- **Result of the rig: the tint itself is right.** Debug 13 against the truth (real chunks to RD 32, same rig tint): the river / ocean borders of the lake are the same shapes, no stale or blocky rows, at the level 0 the bench scenes draw (green in debug 1).
- **Seen once, not repeatable (3 more runs, a fresh cache run included):** pale chunk-sized rectangles beside the real water, with a bright rim. Nothing in the clipmap code explains it (the rows are one-go equal, `an_incremental_clipmap_equals_one_built_in_one_go`);
  the likeliest cause is a load-in state (chunks whose band cells arrive on their own channel after the chunk: `notify_chunk_biomes`; until then the column biome tints the whole chunk).
- **A thin rim at the real edge** (+25 in blue over 1 block, in the point-sampled stretch only: `MC_LOD_POINT=0` removes it, and it moves with the water animation frame): the LOD water point-samples out to the real radius + plants band (a square, so a straight line when
  the camera looks along an axis: "position dependent"). Not fixed (no systematic cause found; the rig has no colour step beyond it).
- **Fixed (cause found in code):** the real renderer's 3 x 3 tint blend at the edge of the loaded chunks took PLAINS for a column of an unloaded chunk (`ChunkMapView::biome`), so the outermost column of a lake blended with white: a one-block line of another
  water colour at the seam wherever the water tint is not white (swamp, a band biome), while the distant terrain's own blend uses the true biomes. With `lod` on the unloaded column now takes the nearest column of a loaded neighbouring chunk (`edge_biome`; lod off: plains as before).
  Not visible in the rig's pictures (the seam water band hides that column: real alpha is 0 at the edge); test `edge_biome_tests`.
- No cache / COMPAT change. GPU: no shader change except the debug branch of view 13 (taken only with `MC_LOD_DEBUG=13`).
- Open: the user's two shots need their world (band biome water colours) to reproduce; the rig world has none.
