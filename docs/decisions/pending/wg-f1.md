# WG-F1: custom surface biomes and their placement (decisions the spec left open)

Code: `mc-worldgen-config/src/types.rs` (`BiomePlacement`, `RareVariant`, `SubBiomeRule`, `Climate`, shape fields of `BandBiome`), `mc-core/src/biome_layer.rs` (+ `biome_layer/f1_tests.rs`),
`biome.rs` (`CustomBiomes`), `biome_source.rs` (`with_gen_config`), `world-studio/src/surface.rs` (page "Surface biomes"). Tests: `mc-core/tests/wg_f1_surface.rs`,
`mc-worldgen-config/tests/f1_surface.rs`, studio `map::tests::the_map_of_a_custom_config_is_the_servers_biome_at`. Screenshots: `docs/extensions/worldgen/img/f1_surface_*.png`.

1. **One list for definitions.** A surface biome IS a `band_biomes` entry (same fields, same id registry from 40, same `MCRS|Biomes` sync to the client, same E3 editor) with two new
   optional fields `base_height` / `height_variation` (absent = plains 0.1 / 0.3; absent keys leave every existing hash alone). A biome may be a vertical band, a surface biome, or both.
   The old validator rule "the layer stack may not pick a band biome" is gone (a defined biome may even be a row of `layers.biome_table`).
2. **Placement lists live in `layers`**, by biome id: `placements` (weighted rows), `rare_variants`, `sub_biomes`. Empty = vanilla: the three keys are left out of the hash while empty (the
   document still lists `[]` so the Studio can edit them). Vanilla builds the same layer tree (no extra layers, same tables): hash `15e51225ee32624c` and the frozen goldens unchanged.
3. **Weighted pick per climate group.** Temperate = every land cell; snowy = cells `AddSnowyBiomes` marked. A placement has `climate` temperate / cold / any. The snowy regions draw from
   the table + their placements, keep a taiga pick and every placed cold biome, and turn everything else into `cold_fallback` (so a cold row displaces ice plains).
4. **Rare variant** = the mushroom island's rule generalised: judged on the BiomeInit grid (256-block cells), cell in `parents` -> variant with chance 1 in `odds` if the (2r+1)^2 square
   (`min_size` r, 0..4) is parent or in `neighbours`. Optional `shore` biome replaces the beach next to ocean. Variants with ocean as a parent are protected from the river branch
   (the vanilla mushroom island is protected by being part of the island layers; ours is added after BiomeInit).
5. **Sub-biome rule** = the hills rule generalised, judged right after `RegionHills` (64-block cells): parent cell with four parent neighbours -> sub-biome with chance 1 in `odds`.
   Rules chain in list order (a later rule sees earlier results); the vanilla hills run first, so a parent can be a vanilla hill biome.
6. **Lookups**: a column id past 22 resolves through the generator's config on the server (`BiomeSource::biome`, `World::biome_for_id`) and through the synced definitions on the client
   (`client_bands::biome_of`; grass / foliage / water tint from the definition's colours, sky / fog stay the temperature's for a column biome). Spawns: the definition's four lists;
   decoration: its `decorator` (`GenConfig::decorator` falls back to it). Structures (villages, temples) only know the vanilla ids, so they never start in a custom biome.
7. **Studio**: new page "Surface biomes" (E3 editor + terrain shape rows, a "New surface biome" button that adds biome + a weight-1 temperate row, the three placement lists). The 2D map
   colours a custom biome with its grass colour (as E3 does for bands) and names it by title; the rarity simulator counts ids up to 254. 3D biome-colour overlay and the atlas tint
   still treat a custom column biome as grey / plains (left).
8. **Left / not done**: per-biome shaping beyond base height / variation (F2), the full builder UI and test bed (F3), a "neighbour must be X" constraint that differs per direction.
   Ice / snow decoration of a cold custom biome follows its temperature; no extra snow rules.
