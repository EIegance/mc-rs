# wg-beta-2: Beta 1.7.3 interior of regions (PRESETS-2 slice 11)

Decided by the agent where the spec was silent; the user may overrule. Code: `mc-core/src/beta/region.rs`, `overworld.rs` (`beta_regions`, `generate_beta_core`,
`beta_blend`, `fill_terrain_cells_ext`), `overworld/regions.rs` (`beta_cols`), `world/beta_pop.rs` (`populate_beta_shifted`), config `RegionInterior::Beta`.
Tests: `mc-core/tests/wg_beta_region.rs`, `beta/region.rs` unit tests, `mc-worldgen-config/tests/regions.rs`, Studio `region_tests`.

1. **Config**: `RegionInterior::Beta { y_shift (default -1, -8..=8), structures (default false) }`. Validation needs the 11 `beta_*` band biomes (ids 40..=50) in the
   config (`BandBiome::beta_set()`); the Studio button "Add a Beta 1.7.3 region" adds region + biomes. No preset added (the recipes slice owns "Beta Lands" as a
   preset; `RegionDef::beta_lands()` is its definition: spacing 4096, chance 0.2, radius 900-1400, edge 128, rivers avoid).
2. **Shift**: region block `(x, z, y)` = Beta block `(x, z, y - shift)`; row 0 is always bedrock (Beta's row 0 is dropped), air above Beta's 128.
3. **Core / band**: the `inside` field (smoothstep over `edge` blocks) is the blend weight per column. All 256 columns at 1 = core chunk = Beta's own chunk (terrain,
   surface, caves) shifted. Otherwise an edge chunk: per block the 1.6.4 density is mixed with Beta's interpolated density (Beta's trilinear fill, shifted) by the
   weight, so the ground is continuous; columns with weight >= 0.5 then get Beta's surface pass (own `Random`, seeded as in b1.7.3) and the `beta_*` biome; the
   rest keep the 1.6.4 surface. Caves in edge chunks are the 1.6.4 carvers' (Beta's caves only in core chunks), so a cave ends at the core's chunk border.
4. **Populator rule**: a chunk is populated by the b1.7.3 populator (on the model world, shifted) when its population centre (block `16 cx + 16, 16 cz + 16`) has
   weight 1 (core); every other chunk by the 1.6.4 populator, which decorates by the biome at its centre (a `beta_*` biome where the column is at least half Beta).
5. **Biome map**: the 1.6.4 noise-biome layer keeps the parent biome inside a Beta region (only the river `avoid` flag applies); Beta biomes exist per block in chunks.
6. **Rivers**: Beta terrain has none. The region's `rivers` setting applies to the 1.6.4 side: `avoid` keeps the river layer out of the footprint, `normal` / `valley` /
   `canyon` let it reach the edge band, where the blend fades it out as the weight rises.
7. **Structures**: Beta-populated chunks place none unless `structures` is true (then the 1.6.4 structure step runs first for that chunk). Structure starts that begin
   in a core still exist and show in neighbouring edge chunks (rare; later: suppress starts inside Beta cores).
8. **Two Beta regions** with different `y_shift` touching inside one chunk: the first one's columns win (the rest weight 0). Not reachable with the 1024+ spacing rules in practice.
9. **Studio far-field / `corner_tops`** ignore the Beta interior (they read the 1.6.4 density only); the 3D preview and chunk generation are exact.
10. `mc_update::COMPAT` not bumped: no block / item id, packet or world format change (optional config key, existing band-biome sync).
