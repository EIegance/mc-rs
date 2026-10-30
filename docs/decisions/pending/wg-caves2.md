# WG-CAVES2: more cave types for the deep (decisions the spec left open)

Code: `mc-worldgen-config/src/cave_kinds.rs` (layers, rules, rift shapes, `ExtraCarver::compiled_layers`), `caves.rs` (kinds, fields, deep presets), `validate.rs` (`cave_kinds`),
`document.rs` (hash strip); `mc-core/src/overworld/extra_carvers/{fields,worms,geode,rules,noise}.rs`, `deep_gen.rs` (`cell_tags`); `world-studio/src/caves2_ui.rs`.
Tests: `extra_carvers.rs` tests, `mc-core/tests/wg_caves2.rs`, `mc-worldgen-config/tests/caves2.rs`, `caves_ui::tests`, the exactness fuzz (new kinds, recipes, rules drawn).

1. **Kinds**: `ExtraKind` got cheese, noodles, sheets, tubes, rifts (`variant` wide / narrow / branching), geode (crystal rooms), recipe, fluid_zone. Cheese / noodles / sheets / fluid zone are
   recipes written from `frequency` / `size` / `scale` / `spacing` / `pillars` (`compiled_layers`); "Turn into a recipe" in the Studio copies those layers into a recipe carver.
2. **Hash**: every new key lives in the extra carver and is left out of the hash at its default (0, empty list, no band biome, narrow rift); vanilla stays `15e51225ee32624c`, old F6 carvers hash as before.
   Files always hold the keys (the Studio edits never add a key). Engine version unchanged: new kinds only.
3. **Recipe maths**: a layer is `(ridge(n) * fade(row) - threshold) * gain` on interpolated value noise (grid of 4 blocks, trilinear, ridge / ramps / combine per block, so thin ridges stay thin);
   ops add / min / max / subtract (subtract takes away only the positive part). Cells whose bounds cannot reach above zero are skipped. Scales 4..512, 1..4 octaves, at most 6 layers.
4. **Rows**: the new kinds change only `min_y..=max_y` of their carver (tested); the three F6 kinds keep their old shapes (their output is frozen).
5. **Surface rules**: per carver (any kind, also the F6 ones), at most 8. A solid block next to a cell the carver made is a floor / ceiling / wall candidate; the first rule that fits (face, row range,
   patch noise, chance) replaces it; `inside` rules put the block in the air next to it (cobwebs). Wall candidates across a chunk border are skipped (their cell is unknown there): a wall rule may leave
   a one-block seam at chunk borders. Rules of carvers of an older config in a blended chunk are not applied.
6. **Band biome**: a carver's `band_biome` (id in `band_biomes`) tags every 4x4x4 cell that holds at least 4 of its blocks; the tags go into the chunk's biome cells over the band rules' cells
   (`OverworldGenerator::generate`). The deep carvers' tags are made by running the deep carvers again at core chunk generation (only when a deep carver names a band biome). The
   Studio's 3D preview does not show tagged cells. "Enabled per band biome" (restricting a carver to a band) is not built: use the rows.
7. **Deep early-out fix**: `DeepGenerator::carve` skipped everything when caves and ravines were both off, extras included; extras now run.
8. **Presets**: "Deep: cheese + noodles", "Deep: crystal halls", "Deep: lava lakes" (`deep_only`: listed on the Below bedrock page only). The surface dropdown still has its 8.
9. **Tubes / rifts / geodes** are pure per (seed, carver, lattice node or start chunk) like the F6 starts; rifts reach up to 125 blocks (180 branching), so a rift config scans 19 to 25 chunks round a chunk.
10. **List size**: `MAX_EXTRA_CARVERS` is 12 now (was 8) so one of every kind fits.
11. **Left**: frozen-hash rows for the new kinds (no golden capture here); no per-biome list in the deep band (as F6); fluid zones only flood air that earlier carvers made.
12. **Cost** (Azure VM, release, 1 thread, ms per deep chunk; `wg_caves2::a_heavy_deep_config_costs_a_few_milliseconds_per_chunk`): default deep column 0.54; one carver alone: cheese 0.71, noodles 0.68, sheets 0.61, tubes 0.66, rifts 0.57, geode 0.54, recipe 0.88 (budget 1.5); all 8 new kinds with rules, band tags and 2 stone mixes 4.35 (column + the tags' second carve).
