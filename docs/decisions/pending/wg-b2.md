# WG-B2: World Studio 2D seed map - decisions

Preview pane of `world-studio` (`map.rs` engine, `map_ui.rs` pane). Choices the plan did not settle:

1. **What the map shows.** Biome ids from `BiomeSource::get_biomes` (block resolution) and the terrain stage of
   `OverworldGenerator::build_terrain`; both through the public stages of `OverworldGenerator::with_config`, nothing
   re-implemented (the server's constructor). Height = highest stone block of the terrain stage ("ground") and highest
   non-air block ("surface": the water surface over seas). Not the finished chunk: the surface stage turns the top stone block
   into air/water in some columns (vanilla quirk, 1 block lower) and caves/ravines can open a top. The test checks the
   finished chunk is the terrain top or exactly one lower there (carvers off).
2. **Stage awareness.** Seed or `layers` change -> everything; only `terrain` change -> biomes kept, heights redone; any
   other key (ores, decoration, structures, carvers, surface) -> no epoch, no work. Carvers are not shown on the map.
3. **Progressive, two passes.** Biome colours for the visible chunks first (~0.07 ms/chunk), then heights (~0.4 ms/chunk),
   both nearest the view centre first. Pan/zoom asks for the visible rectangle only; chunks that left the view are skipped
   and asked for again on return. Cache bounded (60 000 chunks, far ones dropped). Zoom-out limit: 192 x 192 chunks in view.
4. **Pool.** Own std threads (cores - 1, 1..8), one generator per worker per epoch (generators hold `Rc`, so they cannot
   cross threads). Epoch = atomic; stale jobs are dropped at the next chunk. A panic in the generator (config that passes the
   validator but breaks the layers) is caught and shown on the map. 70 ms debounce on edits so a slider drag is one epoch
   per pause, not per frame. An invalid document keeps the last map ("Config has problems").
5. **Rarity simulator.** Noise-biome grid (4 x 4 block cells, the biomes the terrain weights read, before the block-level
   Voronoi fuzz) over 2 000 / 5 000 / 10 000 / 20 000 blocks around the map centre; regions = 4-connected cells of one biome
   (border regions count whole); "mean region" = cells x 16 / regions, "spacing" = sqrt(area / regions). A river reads as
   many small regions. Result is marked out of date when the seed or biome settings change; it does not rerun by itself.
6. **Seed field.** A whole number or any text (Java `String.hashCode`, as the game does); empty keeps the old seed. Opening a
   world sets the seed to the world's (once per world). "Random seed" = clock-derived 52-bit number.
7. **Colours** = `Biome.baseColor` of 1.6.4 (the original's biome-map colours), hillshade from the NW, altitude tint, water
   tinted by depth. No chunk grid or coordinates overlay yet; the world origin is a white cross.
8. **Layout.** "Wide" checkbox widens the preview pane (60 % of the window) and puts the legend beside the map. Hooks (env):
   `MC_STUDIO_SEED`, `MC_STUDIO_MAP="x,z,blocks_per_px"`, `MC_STUDIO_WIDE=1`, `MC_STUDIO_RARITY=<size 0-3>`; the screenshot
   waits for the map to finish.

Left: time for a 64 x 64 map is ~30 ms for the colours and ~240 ms for the full shaded map on 8 threads (budget 100 ms):
heights are the cost (the density noise). A coarser height pass for zoomed-out views would fit; not done.
