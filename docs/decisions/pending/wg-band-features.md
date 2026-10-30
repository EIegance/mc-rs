# WG-BF1: feature rules per band cell (decisions the spec left open)

Code: `mc-core/src/populate.rs` (`run_band_rules`, `run_rules`, `BandCell`), `world/band_biomes.rs` (`band_presence`), `mc-worldgen-config/src/validate.rs` (rule `y` range),
`world-studio/src/decoration_ui.rs` (y row range and hints; the band editor already used the shared sections), exactness fuzz `add_band_features`. Tests:
`mc-core/tests/wg_bf1_band_features.rs`, the fuzz (`case % 5 == 2`).

1. **When**: at the end of `biome_decorate`, after the chunk biome's own decoration, its rules and its biome extras. For each band biome with cells in the 2x2 chunks the population reaches
   (`cx..=cx+1`, `cz..=cz+1`), in id order, and with feature rules, its rules run once with the chunk's Random. No band rules, or no cells = an early return, no draw (pin: the vanilla hash and
   all earlier configs decorate as before).
2. **Attempt**: draws x, z (+8, ores without) and y like a surface biome's rule, then is dropped unless the 4x4x4 cell holding it names the band biome (tree, huge mushroom: the cell at the
   ground height `get_height`; patches: at the surface height; everything else: at the drawn y). Veins, lakes and patches spread from the attempt, so their blocks can leave the cell by their own
   reach (a vein is shifted 8 blocks, a lake some blocks): the cell tests the attempt, not every block.
3. **Rows**: a rule without `y` draws over the rows the band's cells span in the area (lowest cell bottom to highest cell top) instead of the feature's vanilla range (the Deep is below 0, so the
   vanilla range would never meet it). A rule whose `y` misses all those rows is skipped whole (no draws): its stream follows only the cells, which every generator makes the same.
4. **Validator**: a feature rule's `y` now allows -128..512 (the tallest world) instead of 0..256. Existing configs are unaffected.
5. **A biome used as both** a chunk biome and a band biome runs its rules for both (chunk-wide as before, then restricted in the cells).
6. **Left**: a band cell's rules use the band biome's own tree mix and class (as the chunk rules do); no per-cell ore replacement list.
