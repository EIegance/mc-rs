# ST-LAYERS-UI decisions (2026-11-02)

- **Where the panel lives.** The Layers panel is a section of the right-hand inspector (under a surface biome's rows on the Vertical
  bands page, and inside a recipe carver on the Caves pages), not a separate dock panel: the selected layer's properties sit right under the
  list, so the selection drives the inspector. Terrain stack = `BandBiome.layers`, cave stack = `ExtraCarver.cave_layers`. Surface / world
  stacks (PRESETS-2 section 2) are not part of this slice.
- **List order.** The top row is the layer applied last (an image editor's order), the document keeps first-applied first. Add puts a layer on top.
- **Seeds follow the layer.** Reorder, duplicate and delete pin `salt` (and mask noise salts) of every layer whose position changes, so a
  layer keeps its pattern when it moves; a copy shares its original's pattern. Pins equal to the default are dropped again.
- **Group / folder layers**: not built (the model has no group type). Biome and Painted masks are listed but disabled (the compiler refuses them).
- **Migration.** A document with node graphs gets one prompt when it opens (Convert / Keep as Legacy layers / Later). Per biome the Layers
  section shows the same choice while the graph exists; classic shaping terms get "Convert shaping to layers". A carver graph that is not a
  plain recipe cannot become cave layers (there is no cave Legacy layer): it stays a graph and keeps carving the same cells, read-only.
- **"What does this do".** Plain-language strips under each layer kind, mask and blend mode (`knob_preview.rs`); the three-thumbnail
  low / current / high strip of PRESETS-2 6.2 is left to ST-ONBOARD. Each layer row and mask has a 24 x 24 picture from the real
  generator (what the layer adds; the mask itself), cached, not recomputed while a slider is dragged.
- **Solo.** Alt+click on the eye shows one layer alone in the 3D view (Studio-only state, replaces the graph eye).
- **Removed.** `graph_ui.rs` and its Graph section; `interior_ui.rs` is untouched (the Rise layer has its own rows).
