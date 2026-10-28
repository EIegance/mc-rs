# WG-F2: the shaping toolkit of custom biomes (decisions the spec left open)

Code: `mc-worldgen-config/src/shaping.rs` (types), `validate.rs` (`shaping`), `mc-core/src/overworld/shaping.rs` (runtime), hooks in `overworld.rs` (`height_map`,
`wide_noise_biomes`, `build_surfaces_ext`), `world-studio/src/shaping_ui.rs`. Tests: `mc-core/tests/wg_f2_shaping.rs`, `wg_f2_f1_pin.rs`, `mc-worldgen-config/tests/f2_shaping.rs`,
studio `shaping_ui::tests`, the exactness fuzz (every 3rd case carries a shaped biome). Bench: `worldgen_bench --shaped f1|f2`. Screenshots: `docs/extensions/worldgen/img/f2_*.png`.

1. **Where it lives.** `BandBiome.shaping: Option<BiomeShaping>` and `BandBiome.surface_rules: Vec<SurfaceRule>`; absent / empty keys leave the document and the hash alone (vanilla
   hash `15e51225ee32624c` and the F1-only pin `wg_f2_f1_pin` unchanged). Only surface biomes (placed by the layers) shape anything. Turning "Own shape" off in the Studio removes both.
2. **A term works through a share**: the biome's part of the blend weights of a column (the 5x5 vanilla kernel, or the wide one). Offsets are summed by share, so a term changes terrain
   only where its biome is (tested per term). Noise terms: `scale` = wavelength of the largest octave (blocks), noise normalised to about -1..1 (gain 2.2), own seed per biome and term.
   Ridged = `(1-|n|)^2` (0..1), billow = `|n|` (0..1), both times the amplitude, so they raise the biome's mean height; the user compensates with the base height.
3. **Height curve**: input `noise` (own noise, `scale`/`octaves`) -> blocks the ground moves; input `y` -> blocks the world is shifted up at that y before the column function (a
   warp; the validator keeps slopes <= 0.95 so it cannot fold; a y curve turns the tall-terrain early-out off for the chunk).
4. **Terraces** snap the column's centre height (before noise) to steps of `step` blocks; `smoothness` 0 = flat treads, sheer risers (riser 8 % of a step); the terrain noise on the
   column is damped by `0.9 * (1 - smoothness)`.
5. **Cliffs** differ from the spec's "slope threshold sharpening": sharpening the terrain selector noise (the first try) did almost nothing (the selector is nearly always clamped
   to 0 or 1). A cliff is now a smoothstep step of `height` blocks where a dedicated noise (`scale`) crosses `threshold`; `sharpness` narrows the step to a face.
6. **Overhang** multiplies the positive part of the 3D terrain noise by `1 + amount` (0..2): ledges, arches, some floating bits (also in the early-out bound).
7. **Peak height** (<= `terrain.max_height`, so a tall config is needed above 128): lifts the biome by 70 % and raises its variation by 30 % of what is missing until the estimated
   crest (centre + 30 blocks per unit variation) is at the wanted y. Not a hard cap: measured crests 161 for 160 and about 240 for 200 (within -20 / +25 % in the test).
8. **Wide blend kernel** (`blend_radius` 9..64 blocks, 0 / <= 8 = vanilla): a pair (column biome, neighbour biome) uses the wider of their two radii, so both sides of an edge see each
   other (50 % at the edge, a ramp over about twice the radius). Same total weight as the vanilla kernel, bump `(1 - smoothstep(d / (r+1)))` per axis, separable; the vanilla
   "higher neighbour counts half" rule is kept only for vanilla pairs. Columns no wide cell reaches, and whole uniform windows, take the vanilla loop or a shortcut (summed-area
   tables), so vanilla-to-vanilla edges are untouched. The biome grid grows to margin = widest radius (<= 16 cells); it is fetched once per 4x4 chunks (tile cache, up to 6 tiles).
   Measured wall at a base 3.0 biome: 12 blocks per column step and 45 blocks over 16 blocks (vanilla) -> 5 and 16 (radius 64).
9. **Surface rules**: first rule whose conditions all hold picks top and filler; conditions: altitude of the surface block, slope (larger height difference to the neighbour columns,
   blocks per block; one-sided at chunk borders, so a slope rule can differ by one column at a border), depth = blocks under the sea level, a noise threshold. They apply before the
   bare-stone (`depth <= 0`) and beach logic. They draw nothing from `Random`; a rule with a sand filler gets vanilla's sand-over-sandstone draw like any sand filler.
10. **Limits**: 16 shaped biomes, 16 rules and 16 curve points per biome, amplitudes +-512, noise scales 16..4096.
11. **Studio**: plain numeric rows + list editors on the Surface biomes page (an optional part = a switch that writes a default object). Polished curve editors, a test bed and a 3D
    overlay of the shares are WG-F3; the 2D map and the 3D biome colours are unchanged. Cache keys of the 3D view and the map include the new fields.
12. **Cost** (PC, one thread, 3 seeds, no structures): vanilla terrain stage 0.3166 -> 0.3168 ms/chunk, hashes identical; the same 256-high config with a placed biome, F1 -> F2
    (every term, radius 64, two rules): terrain stage 0.313 -> 0.372 ms (+19 %), whole pipeline 1.53 -> 1.64 ms (+7 %).
