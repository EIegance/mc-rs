# WG-D7: the generator over the full height range (decisions the spec left open)

- **Two config numbers, one snow number** (`terrain.max_height` 128, `terrain.height_scale` 1.0, `surface.snow_line` 0 = vanilla; World Studio "Tall terrain" section). They
  are left out of the config hash while they hold their default (`document.rs`, `ADDED_KEYS`), so every existing version file and chunk stamp keeps its name; a
  config that sets them hashes apart. `ENGINE_VERSION` stays 1: no existing config's output changed (frozen rows unchanged; three rows added for the new preset).
- **Column height** = `min(terrain.max_height, world top)`, at least the vanilla 128. The raw chunk is `x * 16 * H + z * H + y` (H = `blocks.len() / 256`; 128 is the vanilla
  `x << 11 | z << 7 | y`). A vanilla-bounds world stops at 256 even with a tall config; the world's top reaches the generator through `World::set_bounds` /
  `ChunkSource::set_top` (also lazily in `load_chunk` / `prefetch_chunks`, so the order of "source set" and "bounds set" does not matter), and `start_with_bounds` sets it
  before the spawn area is made (a new tall world's spawn terrain is tall too).
- **Height model**: the vanilla column function of 17 rows is kept (`REFERENCE_ROWS`); above the sea level a rough column is stretched by `1 + (scale - 1) * roughness`
  (roughness 0..1 for a variation of 0.5..1.4: hills grow, plains and forests do not); the noise's vertical scale is divided by `height_scale`. The top fade is at the top of the
  grid. A tall config with scale 1 differs from vanilla only where vanilla terrain was in its own top fade (y >= 112); chunks that stay low are byte-identical (test).
- **Early-out is per chunk, per column bound**: each column's first row that is certainly air comes from its own centre / slope and the noise bound
  (`(2^octaves - 1) * 1.6 / limit_div`; 1.6 > the largest value the port's noise can take, 1.535); the noise region is evaluated up to the highest such row of the chunk.
  Rows above are not read by any cell (tested equal to the full grid, bit for bit). Only grids above 17 rows use it; the vanilla grid is untouched. Blended chunks evaluate the full grid.
- **Bedrock / surface stream**: rows above 127 of a tall column draw no Random (`y < 128 && y <= nextInt(..)`), so a column's stream is the vanilla one.
- **Snow** is a snow layer (id 78) on the highest ground at or above `surface.snow_line`, made in the surface stage; a carver that removes the block removes the layer. The plan's
  vertical biomes (E1) replace this later; it is the minimal "snow above a height".
- **Carvers**: `carvers.max_y`, the cave / ravine start spans and offsets may now be up to 512 (validator + schema); they are cut at the column's top row. Ravine widths above y 127
  reuse the first 128 draws (`yy & 127`): no extra Random draws, so lower ravines are unchanged.
- **Trees**: the 256 (and the 128 of spruce / swamp trees) limit of a tree's space is the world's top in a world with a high band (`tree.rs`, `top()`), vanilla otherwise.
  Other decoration keeps its vanilla y ranges (ores, lakes, dungeons: below 128), lighting of blocks a population writes above 255 stays WG-D4 (band writes are raw).
- **Blend**: the density grid of the new config has H/8 + 1 rows, an old config's grid its own (17 for vanilla); rows above an old grid continue its last row (air). Tall peaks are
  cut down inside the zone (tested: 286 -> 70 at the border chunk, plain again from 7 chunks out). The blend summary of a chunk still reads the core band only (WG-C1 untouched).
- **Preset `tall-mountains`** (extreme hills x4, `max_height` 512, scale 7, snow line 330, carvers up to 440): peaks 370-384 in the test area. It needs a tall world; in a
  vanilla-bounds world it stops at 256 (its frozen rows are made with vanilla bounds). The registry preset list has it; the hint says it needs a Tall height.
- **World Studio**: the 3D preview makes a world as tall as the config asks (`gen3d::preview_top`: 256..512 from `terrain.max_height`), the viewer's column and the "Cut above y"
  slider follow, the camera frames the height. The 2D map and the blend preview still use the vanilla-height generator.
- **Not done** (later slices): the deep band (D8), client / protocol for tall chunks (D5, D6), the integrated client's world creation (D6, `world_load.rs` still starts
  vanilla bounds), the frontier summary of tall chunks, lighting of population writes above 255 (D4).
