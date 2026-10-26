# WG-PERF-1: lossless speedup of ore and spring generation

Branch worktree-agent-abb5d8121c2f71495. Chunks byte-identical (wgbench hashes of the four seeds unchanged).

What changed (bodies and block-access helpers only; no parameters, call sites or draws):
- `VeinFeature::place`: the per-axis ellipsoid terms (`((b + 0.5 - c) / half)^2`) are computed once per box row instead
  of once per cell; same doubles, same sums. Boxes of more than 24 cells per axis take the plain loops. The straight
  port stays as `VeinFeature::place_reference` (doc-hidden) for the differential test and the bench.
- `getSpread` (springs, every flowing liquid): each cell of its 11 x 11 box is read once (3 two-bit answers per column).
  Only when every chunk of the box is in memory: a read of a missing chunk loads it (a world change), so then the
  reads go to the world as before.
- Compact block tables (opacity, light, ticks randomly, has block entity) and id bitmaps (REMOVABLE / PLACEABLE,
  the neighbour no-op list, the callback chains of `set_block_in_chunk`) instead of table rows / list scans.

Decisions: (1) kept the reference copy of `place` in the library instead of a test-only copy so the bench example can use
it. (2) Tried and dropped (no gain): an 8-lane branch-free mask loop for the cells; skipping steps whose box is all air
(21 % of steps, costs about what it saves); reading cells through the section directly (about 5 % of ores).
(3) The light updates behind every ore set are ~0.08 ms per chunk (5 % of the pipeline) and were not touched: a "no-op
update" shortcut needs a proof about stored light that this slice does not make.
