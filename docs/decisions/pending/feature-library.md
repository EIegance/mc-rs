# feature-library: decisions (code only, not compiled; 2026-11-17)

Base: `fix-feature-builder`. 28 new library features beside the 5 presets (33 in all); catalogue in
`docs/extensions/studio/FEATURE-BUILDER.md`, section "The library".

- **Nothing was compiled or run** (brief: no cargo / VM). The tests are written against the real types; a builder compiles the batch.
- **Library API.** `custom_features::library() -> Vec<Preset { id, group, about, feature }>`; `presets()` keeps its signature and
  returns the same list. The Studio's row of preset buttons became one drop-down per shelf (33 buttons did not fit); the hover text is
  the one-line description. `preset_title` is gone (the feature's own name is shown).
- **No biome on any feature, none in a config by default** (brief). Spacings are sparse defaults; the user tunes them.
- **Blocks.** This base has no packed ice (219 is not in `PLACEABLE_BACKPORT_IDS`) and no coarse dirt, so the library uses ice 79 and
  plain vanilla ids only. Ice spikes can move to packed ice when the block lands.
- **New capability 1: `torus` primitive** (ring; natural bridge, fairy ring).
- **New capability 2: `top` mix on a primitive** (grass on the knoll, snow on the boulder). Applied after erosion so an eroded copy is
  still capped; it needs an owner byte per cell, only allocated when a variant uses `top`.
- **New capability 3: `drape` + `drape_on` on the placement** (scree, wildflowers, fairy ring). Per-column ground from the live chunk
  column, at most 6 blocks from the anchor's ground. Order independent because a column lies in one chunk and its copies are painted
  in the global lattice order. Surface / sea floor only (the validator refuses the rest). With `water: avoid` a column whose ground is
  under water is left out, so flowers are not planted in ponds.
- **No air material** (pits, craters, wells): left out; it needs its own rule for what may be dug. Not built.
- **No lily pads**: a floating copy over water can reach shore columns where the pad would sit on sand.
- **Mushrooms on the surface** (fairy ring, stumps) are placed like vanilla's surface mushrooms: they stay until a neighbour updates
  in daylight. Cave mushrooms are valid where they stand.
- **Tests that changed:** the Studio test that put every preset in one config now validates a config's worth (16) at a time.
- **Unsure it compiles** (never built): the egui drop-downs in `features_ui.rs` (closure borrows of `ops` inside `add_enabled_ui`),
  the `owner` bookkeeping in `build_grid`, and the test thresholds that depend on the seed's terrain (`n > 100` draped blocks,
  `gold > 200`, `changed > 500`).
