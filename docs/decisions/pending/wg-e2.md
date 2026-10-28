# WG-E2: vertical biomes on the client (decisions the spec left open)

- **No setting.** The feature is passive: it exists only where a world's config has band biomes (extension `worldgen`), the server sends nothing otherwise (test) and a client
  with no definitions / no cells runs the untouched column paths. A client that does not list the channel (vanilla, old Rust) gets nothing.
- **Channel `MCRS|Biomes`** (`mc-net/src/biome_channel.rs`, separate from `MCRS|Proto2`, so a vanilla-bounds world with cells works too). `Defs` (id, name, title, temperature, rainfall,
  snowy/rainy, grass/foliage/water/sky) is sent before the first chunks and again when the world's list changes (an empty list clears the client's); `Cells` (all palettes of a column,
  core and band sections) follows the chunk packet of each column (also after a REGISTER that came late: one sweep over the columns in view). The core packets 51/56 are unchanged.
  The "when a palette differs" of the spec = a column with no cells sends nothing. Band-section cells are sent with the column even if the section's blocks are not in the window (64 bytes).
- **Registry** (`mc_core::client_bands`): one process-wide list set by the `Defs` message (the mesher's worker threads read it without the world); `World::band_biome_at` uses the
  generator config when there is one (server), else this list. An id with no definition reads as the column biome. Not cleared on a new connection (a new `Defs` replaces it; with
  no cells nothing reads it).
- **Tints** (both renderers share the mesher): grass, oak/jungle leaves, tall grass/ferns, vines and water read the cell at the block's own y (band `colors.grass/foliage/water` replace the
  colormap lookup; a column cell uses the column biome's as before). The (2r+1)^2 blend (vanilla 3x3, `biome_blend` radius) averages the cells at the block's y. Only a section that
  has cells in it or its 8 neighbour chunks takes this path (no tint cache there); every other section runs vanilla's code unchanged. Water tint is the band colour as a multiplier on the
  water texture (Frozen Peaks 0x3938C9 looks dark blue: a config choice, World Studio can change it). Block-break chip particles and CTM biome rules keep the column biome.
- **Sky / fog**: the sky colour of the band at the camera replaces the temperature sky colour and the fog's base colour (before the time-of-day dimming, rain and the depth rules);
  it fades in and out over 1 s (`BandSky::step`, 1/20 a tick), so crossing a band edge does not pop. Overworld only.
- **Rain / snow**: the particle ring uses `biome_at(x, precipitation height, z)`; the streaks use the band cell at max(precipitation height, camera y) of the column (snowy/rainy flags + temperature of the band, so Frozen Peaks snows, Deep Caverns draws none).
- **F3**: the `b:` biome name is the band biome's title when the feet's cell has one (no new line).
- **Cells are not cut to the chunk's bounds on arrival** (a tall world's bounds are echoed after the first chunks); `set_bounds` / `adopt_bounds` still cuts them.
- Evidence scene: `crates/mc-server/tests/wg_e2_scene.rs` (`#[ignore]`, builds the platforms; screenshots in `docs/extensions/worldgen/img/e2_*`).
