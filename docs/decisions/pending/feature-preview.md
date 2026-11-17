# feature-preview: decisions (2026-11-17)

- **One generic block preview.** `world-studio/src/block_preview.rs` holds the stage (a small flat world with a grass / water / cave floor /
  cave ceiling ground), the mesher, the software rasteriser call, the debounce and the panel (`Preview::show(key, grow closure)`).
  `tree_preview.rs` and `feature_preview.rs` only grow samples. The tree preview's look and tests are kept (its colours moved, more block ids).
- **Writes are raw** (`Chunk::set_block`, no light / neighbours / callbacks) for the stage's ground and the feature copies; the tree samples still
  go through `place_custom_in` on the world.
- **Water** is drawn after the opaque faces, see-through (alpha 0.45, no depth write); an opaque face behind water is drawn.
- **A ceiling is seen from below**: its pitch range is -1.4..0.1 (a floor's -0.1..1.4); a new ground resets the pitch.
- **The paint rule is shared**: `writable` moved from `overworld/custom_features.rs` to `custom_feature.rs` (pub), unchanged.
- **`custom_feature::sample(f, seed, k)`** is slot k of `grow_samples` (same grid) plus its own sink and lift draws (a separate hash stream, so
  `grow_samples` is unchanged).
- **Preview limits**: one copy per sample (no clusters), no biome / slope / y-range tests, floating lift capped at 24, water depth = middle of
  `water_depth` clamped 1..12.
