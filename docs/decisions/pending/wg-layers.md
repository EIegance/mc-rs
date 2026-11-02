# WG-LAYERS (slice 1 of PRESETS-2): decisions

Layers compile to the WG-T2 graph (`mc-worldgen-config/src/layers.rs`); the evaluator is unchanged. Choices the plan left open:

1. **Where the stack lives.** `BandBiome.layers: Vec<TerrainLayer>` (empty = absent, skipped in the file and the hash) and
   `ExtraCarver.cave_layers: Vec<CaveLayer>`. A biome has classic terms, a graph or layers, never two (validator); only the blend
   radius may stay on `shaping`. Readers call `BandBiome::terrain_graph()` / `ExtraCarver::field_graph()` (borrowed graph or the compiled stack).
2. **`salt` is `Option<u32>`** (plan: `u32`). Exactness needs "explicit variant 0" and "auto" apart. `None` = `100000 + 8 * index + slot`.
   Conversions write explicit salts (classic seeds 1..5; `1000 + id` for a graph noise without a seed variant).
3. **Layer kinds in this slice**: noise, curve (noise / interior / height-so-far input; the `y` input is the height warp), terraces, cliffs,
   rise, peak, overhang, stamps, legacy_graph. `Cone` and `Plateau` come with slices 10 and 12. Masks `biome`, `ocean_distance`,
   `region`, `painted` and the curve inputs `ocean_distance` / `region` exist in the types but the validator refuses them until their slice.
4. **Modifiers** (terraces, peak, overhang): strength x mask lerps the old ground to the reshaped one; their gap / damping / overhang outputs
   are scaled by the same factor. At most one visible of each; one height warp; one legacy graph (its node ids are kept; a lone plain legacy
   layer runs the graph verbatim).
5. **Hidden layers** are in the hash (an edit). Names are hashed too (a rename is an edit; keeps the store's "same hash = same file" rule).
   Hiding a layer does not move any seed (auto salts count ALL layers); inserting or reordering layers with auto salts does, so the
   Studio must write an explicit salt when it creates a layer.
   A stamps layer's node id is `2000 + index`.
6. **Size limits for a compiled stack**: 24 layers, 160 nodes, 16 noise nodes (hand-built graphs keep 48 / 8).
7. **Feather** = blocks added to the fade of the layer's height masks and to the end of its interior masks (the plan left it open).
8. **Cave layers**: `CaveLayer = NoiseLayer + name + visible + masks (height rows, noise 0..1) + salt`; a mask multiplies the layer's
   noise before the threshold. Seed = `salt` or the layer's index in the full list (a hidden layer keeps the seeds of the rest).
9. **Conversion is verified**: `layers_from_graph` / `cave_layers_from_graph` only return layers when `Graph::semantic_key()` of the compiled
   stack equals the original's; otherwise one `legacy_graph` layer (terrain) or the graph stays (caves).
10. No `mc_update::COMPAT` bump: no packet, block, item or world-format change; a document that uses `layers` is not readable by an older
    build (unknown key) but no shipped config uses it yet.
