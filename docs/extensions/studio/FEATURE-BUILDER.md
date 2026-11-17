# Feature builder (World Studio): custom surface features from shape primitives

Status: alpha (2026-11-16). Code first; the user plays it and reports bugs.

## The user's answers (2026-11-16, binding)

- **Shape.** From primitives, sizes as ranges so every copy differs. No voxel painting, no in-game schematic capture.
- **Variation.** Random rotation + mirror; block mixes (e.g. 60 % cobble / 30 % mossy / 10 % gravel) rolled per block; several weighted
  variants per feature; erosion (drop edge blocks at random) and scale.
- **Placement.** Rules like formations (biomes, spacing/chance or count, sink depth, slope limit, avoid water); also underground (caves), sea
  floor and floating; clusters (groups of N within a radius).

## Where things are

| Piece | File |
|---|---|
| Config types, presets, validator | `crates/mc-worldgen-config/src/custom_features.rs` (`GenConfig::custom_features`) |
| Shape engine (pure: points, `build_grid`, `grow_samples`) | `crates/mc-core/src/custom_feature.rs` (+ `custom_feature_tests.rs`) |
| Generator pass (ground, caves, painting) | `crates/mc-core/src/overworld/custom_features.rs` |
| Studio page (Placement page, below Rock formations) | `crates/world-studio/src/features_ui.rs` |
| Generator tests | `crates/mc-core/tests/custom_features.rs` |

Hooks in shared files: `types.rs` (field), `lib.rs` (module), `validate.rs` (one call), `pack.rs` (biome id remap), `overworld.rs` (field, two
calls, `generate_base` after the formations and `generate_stages` after the carvers), `gen3d.rs` (a config with custom features regenerates
everything), `ui_pages.rs` (section call, issue paths, reset).

## Data model (`custom_features`, a list; empty = vanilla, left out of the document and the hash)

`CustomFeature { version (1), name, hidden, variants[], variation, placement }`

- **Variant** `{ name, weight, primitives[] }`: a copy picks one variant by weight. 1..=8 variants, 1..=24 primitives.
- **Primitive** `{ kind, mode, size[3][2], offset[3][2], axis, flip, yaw[2], noise, chance, material[] }`
  - `kind`: `sphere` (ellipsoid), `box`, `cylinder`, `cone`, `line` (1 wide, a log), `blob` (noisy sphere, noise >= 0.35).
  - `size` = full extents x, y, z in blocks, each `[min, max]`, drawn per copy. `offset` = the centre relative to the anchor (y = 0 is the first
    layer above the ground). `axis` for cylinder, cone, line (the size along it is the length). `yaw` degrees about the vertical axis.
  - `mode`: `add` or `carve` (cuts the shape built so far: hollows, arches). Primitives apply in order.
  - `material`: a mix `[{ block, meta, weight }]`, rolled per block; block 0 leaves a gap. A log (17, 162) in a `line` or `cylinder` gets the
    orientation meta of its axis (kept right through a quarter turn). Leaves (18, 161) get the no-decay bit. Refused as materials (2026-11-17
    audit): fluids (allowed only in a `surface` or `sea_floor` copy with `replace` = ground), fire, portals, tile-entity blocks (chests,
    spawners, signs...), attached blocks (torches, rails, doors, buttons...) and the anvil and dragon egg. Sand and gravel are allowed: one that
    a copy leaves hanging over air, a fluid or fire becomes sandstone or stone (`settle`; a carver that undercuts it later leaves it
    floating, as vanilla sand does). Plants stay allowed.
  - `chance`: the primitive is only part of some copies.
- **Variation** `{ rotate, mirror, scale[2], erosion }`: rotate = random quarter turn, mirror = random x flip, scale multiplies sizes and offsets,
  erosion = the chance that a block with an air neighbour is dropped (judged on the grid before erosion).
- **Placement** `{ biomes, spread, spacing, chance, count, where, sink, height, slope_max, water, water_depth, y_range, cluster, replace, foot }`
  - `spread`: `lattice` (one point per `spacing` cell, accepted with `chance`) or `per_chunk` (`count` points in every chunk passing `chance`).
  - `where`: `surface`, `sea_floor` (needs water, whatever `water` says), `cave_floor`, `cave_ceiling` (the shape hangs upside down), `floating`
    (`height` blocks above the ground, or above the sea over water).
  - `sink`: blocks the anchor sinks into the ground. `slope_max`: the biggest height difference between 4-block grid columns under the footprint.
  - `water`: `avoid` (default), `allow`, `only` (+ `water_depth`). `y_range`: the anchor's y. `cluster { count[2], radius }`: members around each point.
  - `replace`: `soft` (air, water, plants; default), `ground` (also the ground blocks), `anything` (all but bedrock).
  - `foot`: a column whose lowest block hangs over air or water is extended down this far.
- Bounding cap: a copy is clipped to x, z in -12..=12 and y in -6..=17 round its anchor (the build box).

## How it generates

- Points are a pure lattice: SplitMix64 hashes of (world seed, feature index, cell); never the generator `Random`. Positions snap to the 4-block
  density grid. A chunk visits every point whose box touches it, builds the copy (cached) and writes only the cells inside the chunk.
- Surface, sea floor and floating copies read the ground off the density grid (as formations do) and are written in `generate_base`, after the
  formations (so the Studio map, the 3D view and the LOD seed show them). They can be cut by caves afterwards.
- Cave copies are written after the carvers. The verdict (which cave of the centre column) is always read from a scratch generator of the
  same config without custom features (and without chunk blending), also for the chunk being made: the live chunk already holds the surface
  copies and a blended carve, so reading it made the verdict depend on which chunk asked first (2026-11-17 audit fix).
- Caches (LRU, pure functions of their keys): 1024 built copies, 256 chunk density grounds shared by all verdicts, 32 scratch chunks.
- Off = vanilla: no custom features means `None`, no code runs, no Random draw; the config hash and document are unchanged.

## Live 3D preview

Each feature group shows a small 3D view beside its settings (above them when the page is narrower than 720 points): 4 sample copies
(`mc_core::custom_feature::sample`, the copies of the `grow_samples` hook, with their own sink and lift draws) in a row, gap 3, on the ground of
the placement: a grass plate (surface, floating), a sand floor under water (sea floor or `water: only`, depth = the middle of `water_depth`,
1..12), a stone cave floor, or a stone ceiling the copies hang from (seen from below). The copies are written like the generator paints them:
anchor `ground + 1 - sink` (floating: `+ lift`, at most 24 in the preview), upside down from a ceiling, the replace rule against the plate, foot
rooting. Not shown: clusters, biome / slope / y-range tests (a sample always stands). It re-grows 150 ms after the last change; "Another sample"
draws new seeds; drag orbits, the wheel zooms (the page does not scroll under it), double click resets.

The view is the Studio's generic block preview (`world-studio/src/block_preview.rs`), shared with the tree editor's preview
(`tree_preview.rs`): a grower closure writes blocks into a small flat world (`Stage`), the panel meshes and rasterises it in software.

## Known limits (alpha)

- Block picker: a combo of 30 common blocks plus a free id field (the Studio has no full block name table yet).
- Cave features are not in the Studio map or 3D view (those stop before the carvers); they are in the game.
- A surface copy can be cut by a cave carved afterwards (cobblestone is not carved by vanilla caves; stone is).
- Slope and water are judged on 4-block grid columns, not on every block.
- Config files without the field load as before; `FORMAT_VERSION` is unchanged (an additive field).
- Unknown keys are refused (`deny_unknown_fields` on every struct), as in the rest of mc-worldgen-config; a newer pack is refused by an older game or Studio.
