# WG-E1: vertical biomes on the server (decisions the spec left open)

- **Config**: `GenConfig.bands` (rules: `biome` name, `below`, `above`, `where_surface_above`, `parents`; first match wins) and `GenConfig.band_biomes` (name, id from 40,
  title, class `kind`, temperature, rainfall, snowy/rainy, top/filler block, `colors` grass/foliage/water/sky for the client (E2), a `decorator`, `spawns` lists). Both default
  empty and are left out of the config hash while empty (every existing hash, version file and stamp is unchanged; the document still lists `"bands": []`).
- **Ids** come from the config (explicit `id`), and `WorldGenStore::add_version` records them in `biome_ids.json` (`BiomeRegistry::ensure`): a config whose id or name clashes
  with the world's registry is refused before anything is written. The layer stack may not pick a band biome (validator).
- **A cell** is 4x4x4 blocks and is judged whole: `below` = the cell's top block is under it, `above` = the cell's bottom block is at or over it. `where_surface_above` and
  `parents` read the cell's centre column (index 2 of the 4x4), the surface being one over the highest non-air block of the terrain BEFORE the surface rules and the carvers
  (so the surface stage can read the cells). Cells are evaluated for the deepest world (y -128 up to the world top) and `Chunk::adopt_bounds` drops those outside the world's bounds.
- **Storage**: `Chunk.biome3d` = per signed section a 64-byte palette, 255 = the column biome; a section with nothing to say has no entry, a chunk with no entry has `None`. Saved as the
  list `MCRS.Biomes3D` (`{Y, Cells}`) in the Level compound whenever present (next to the v2 tags, but not tied to `ExtBands`: a vanilla-bounds world can have cells too). A damaged entry is
  skipped (reads as the column biome). Cells reach the chunk through `RawChunk.bands` (generator state `last_cells`), so the performance layer's workers need nothing else.
- **Unknown id**: a cell whose id the world's current config does not define reads as the column biome (a later config version that drops a band biome turns old cells into the column biome).
- **Surface rules**: at the first stone of a run, the band biome's top/filler blocks (and temperature for the sea-level ice) replace the column biome's. `surface.snow_line` stays as it was.
- **Snow / weather**: `can_snow_fall`, `can_freeze`, `is_raining_at`, the random tick's rain/cauldron check and the snow golem trail read `biome_at(x, y, z)`; snow cover on the peaks is the population's
  `snow_and_ice` at the precipitation height (no snow layers in the surface stage). Fire's humidity and the slime/swamp rules keep the column biome.
- **Decoration**: the number of attempts is still the column biome's (the stream of a chunk does not depend on the bands). Each attempt is judged at the place it was drawn: in a band cell it runs only
  if the band's own count for that feature is above 0 (trees use the band's class and big-oak instance). A plant is tried 128 times within 8 blocks of its origin, so a few spill over a band's edge.
  Pumpkins follow `flower_attempts`. Ores, lakes, dungeons and springs ignore bands.
- **Spawning**: `pick_spawn_entry` uses the band biome's four lists at the spawn cell (fortress and witch hut still win). Deep Caverns: cave spiders, no animals, bats; Frozen Peaks: no slimes, no animals.
- **Presets**: `tall-mountains` now has `deep_caverns` (id 40, `below: 0`) and `frozen_peaks` (id 41, `above: 200` where the surface is >= 200, parents extreme hills / ice mountains / hills edge)
  and no snow line. Its old definition is kept as the hidden preset `tall-mountains-classic` (`LEGACY_PRESET_IDS`), whose three frozen rows moved to that name unchanged (their hashes are the same);
  `tall-mountains` rows were blessed anew (engine stays 1: no existing config's output changed; seeds 7 and 42 give the same hash in a vanilla-bounds world, 12345 differs). The old tests use classic.
- **Not done** (E2/E3): the client gets no biome definitions or cells (`biome_at` on a client reads the column biome), sky/fog/colour by camera biome, the Studio band editor and side view.
