# WG-INTERIOR: interior distance + interior rise (decisions the spec left open)

Code: `mc-worldgen-config/src/shaping.rs` (`InteriorRise`, `Easing`, `SummitNoise`; `BiomeShaping.interior_rise`), `validate.rs`, `mc-core/src/overworld/interior.rs`
(field), `overworld/shaping.rs` (`apply_terms`), `world-studio/src/interior_ui.rs`. Tests: `mc-core/tests/wg_interior.rs`, `mc-worldgen-config/tests/interior_rise.rs`,
`interior.rs` unit tests, `interior_ui::tests`, the studio exactness fuzz (40 % of the shaped fuzz biomes carry a rise). Bench: `worldgen_bench --shaped f1|interior`.

1. **Where it lives.** A part of the biome's shaping (`shaping.interior_rise`), so it reuses the validator, the packs (a pack is the document), the Studio JSON editor and the
   `has_terms` gate. Absent = key absent = hash and terrain unchanged; no `Interior` is built (`interior_distances` returns `None`). No `COMPAT` bump: no packet, block or
   world-format change (generation is server-side; the config document only gains an optional key).
2. **Resolution: the 4-block noise-biome cell, no interpolation.** The density columns of a chunk sit exactly on cell corners, so the field is computed at the cell grid the
   height blend already reads and sampled exactly (the spec's "coarse then bilinear" is not needed). Distance = exact Euclidean (Felzenszwalb) to the nearest *seed*, a cell
   with a 4-neighbour of another id; both sides of an edge are 0 (not half a cell); capped.
3. **Cap per world = the largest `full` of the biomes that have a rise** (<= 512), not a separate setting: a smaller cap means a smaller window and cheaper tiles.
4. **Tiles.** 128 x 128 cells (32 x 32 chunks), window = tile + (cap + 1) cells each side, 6 tiles cached per generator. A cell depends only on seeds within the cap, so the
   result is independent of tile alignment and of the order chunks are made in (tested). "Different biome" = a different noise-biome id of the same layer stack the heights use
   (rivers, oceans and the vanilla biomes all count, so a river through a valley cuts its interior).
5. **Only the biome's own columns rise.** Biome A's rise counts at a column whose own noise cell is A, times A's blend share. The edge is 0 on both sides, so with `start >= 0`
   the rise is continuous across an edge; the wide blend of neighbours still smooths the foot of the mountain.
6. **Where the rise enters.** First term of pass 1 of `apply_terms`: the height offset moves the column's centre (so the density, overhangs and caves behave as for any other
   term), before cliffs, peak height and terraces. In a stretched tall column the offset is converted so `height` is real blocks of ground.
7. **Easing.** linear, smoothstep (default), ease_in (t^2), ease_out, ease_in_out (cubic), exponential ((e^5t - 1)/(e^5 - 1)), custom (piecewise-linear `curve`, points 0..1 -> 0..1,
   1..16 points, flat beyond the ends; the ends 0 and 1 are implied). **Sharpness** (0..1) = the factor to the power `1 + 3 * sharpness` (flanks lower, last stretch steeper).
8. **Summit noise** = a ridged `(1 - |n|)^2` or billow `|n|` noise of its own seed, amplitude times the (sharpened) rise factor: no crags where the rise is 0.
9. **Studio.** The F3 graph widget is tied to `height_curve`, so the custom easing is edited with numeric point rows (add / remove) plus a small plot of the resulting easing.
   The Interior rise rows sit at the end of the Surface biomes editor (they create the shaping object when switched on). The overlay ("Interior" checkbox on the map header) and the
   check ("Deepest point in the map") come from a background scan of a 384 x 384 cell window (1536 blocks) round the map centre, made by the generator's own field.
   The profile charts do not draw the rise (a fixed-biome line has an infinite interior, so the chart would only show a constant lift).
10. **Limits.** `start` 0..512, `full` >= start + 4 and <= 512, `height` +-512, curve 16 points, summit as the ridged / billow terms. The summit y still needs a tall config
    (`terrain.max_height` above it, tall world above y 256) as with `peak_height`; the validator does not check the rise against the height limit.
