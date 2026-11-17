# biome-lakes (user 2026-11-16: water pools per biome, a clear "off")

- Fields: `decorators[].water_lake_chance` and `decorators[].lava_lake_chance` (also in `band_biomes[].decorator`), optional,
  "1 chunk in N", 0 = none, absent = the world-wide `features.*_lake_chance`. A biome's water number also replaces vanilla's
  hard-coded "no water lakes in deserts" (set a desert to 2 and it gets lakes); unset keeps vanilla.
- 0 also valid for `features.water_lake_chance` / `features.lava_lake_chance` (0 draws nothing; values in (0, 1) stay refused).
- "Lakes allowed" (`place_lakes`) keeps its current meaning: it gates the water/lava SPRINGS of the biome, not the lake pools
  (vanilla has no flag for pools). I did NOT make it an alias for "no lake pools": every custom biome made with
  `no_decoration` has it false and would silently lose its pools, changing existing packs. Per-biome 0 is the way to turn pools off.
- Format: `FORMAT_VERSION` is now 2 (what this build reads, one identity migration 1 -> 2); a config is WRITTEN in the oldest format
  that holds it (`WorldgenConfig::format()`): 1 normally, 2 when a world-wide lake chance is 0 or any per-biome lake chance is set.
  An older build then refuses the file as "written by a newer version" instead of reading 0 as "1 in 0" (a lake in every chunk).
  Vanilla / unset configs stay format 1, so their text and pinned hash are unchanged (the hash covers the format).
- Studio: rows live in `schema::BIOME_LAKE_ROWS` (not `SPECS`: that table needs a value in the vanilla document, and an unset
  key is absent), drawn by `ui_pages::lake_row` on the Decoration page with an "own value" checkbox ("world value" when off).
  Custom surface biomes (`surface.rs`) have no row yet (that file was off limits); the config accepts the keys there.
- `vertical.rs` got two lines (`water_lake_chance: None, lava_lake_chance: None`) in its `BiomeDecorator` literal, which no longer compiles otherwise.
- Draws: the same `nextInt` draws as vanilla; a chance of 0 skips the draw entirely (stream shifts, as `deep.lava_lake_chance` 0 does).
