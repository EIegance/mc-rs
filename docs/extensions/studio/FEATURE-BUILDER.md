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
  - `kind`: `sphere` (ellipsoid), `box`, `cylinder`, `cone`, `line` (1 wide, a log), `blob` (noisy sphere, noise >= 0.35), `torus` (a ring, see the library section).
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
  - `top`: a mix for the blocks of the primitive with nothing over them (see the library section).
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
  - `drape`, `drape_on`: the copy follows the ground column by column (see the library section).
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

## The library (feature-library, 2026-11-17)

`custom_features::library()` lists every ready-made feature as `Preset { id, group, about, feature }` (`presets()` is the same list as
`(id, feature)`). The Studio shows one drop-down per shelf ("or start from the library"); hovering an entry shows its line. A library
feature is a starting point: it is copied into the config and edited there. **None names a biome** (the user says where each goes) and
none is in a config by default. All blocks are vanilla 1.6.4 ids (this base has no packed ice or coarse dirt: ice 79 and dirt 3 are used).

| Shelf | Feature (id) | What it is | Where, spacing, notes |
|---|---|---|---|
| Rocks | Mossy boulder (`mossy_boulder`) | A mossy cobblestone boulder, half sunk in the ground. | ground, 28 |
| Rocks | Rock pile cluster (`rock_pile_cluster`) | A scatter of small rocks. | ground, 48, clusters of 4-8 |
| Rocks | Stone arch (`stone_arch`) | A block of stone with a hole worn through it. | ground, 160 |
| Rocks | Tor (`tor`) | A stack of weathered boulders, the bare top of a hill. | ground, 96, up to 3 stacked lumps |
| Rocks | Standing stone (`standing_stone`) | A lone upright stone, taller than a man. | ground, 120, level ground |
| Rocks | Stone circle (`stone_circle`) | A ring of standing stones on level ground. | ground, 384, 8 stones (each 85 %) + a slab (40 %) |
| Rocks | Rock spire (`rock_spire`) | A tall needle of rock. | ground, 144, a cone up to 15 high |
| Rocks | Natural bridge (`natural_bridge`) | A slender span of rock, worn through by wind and rain. | ground, 224; a ring on edge (new `torus`) |
| Rocks | Scree patch (`scree_patch`) | Loose gravel and stones lying on the slope. | ground, 64; follows the ground (new `drape`), replaces the top block of stone, grass or dirt |
| Rocks | Ore-streaked boulder (`ore_boulder`) | A boulder showing a seam of coal, and sometimes iron. | ground, 96 |
| Rocks | Hoodoo (`hoodoo`) | A sandstone pillar under a harder cap. | ground, 72, clusters of 1-3 (deserts) |
| Wood and plants | Fallen log (`fallen_log`) | A fallen tree trunk. | ground, 40 |
| Wood and plants | Hollow log (`hollow_log`) | The hollow trunk of a great fallen spruce. | ground, 80; 3 x 3 trunk with a carved core |
| Wood and plants | Tree stump (`tree_stump`) | What is left of a felled tree, sometimes with a mushroom on it. | ground, 24, clusters of 1-3 |
| Wood and plants | Dead tree (`dead_tree`) | A bare trunk with a broken limb or two. | ground, 56 |
| Wood and plants | Shrub (`shrub`) | A low leafy bush around a short stem. | ground, 16, clusters of 1-3 (leaves do not decay) |
| Wood and plants | Wildflower patch (`wildflower_patch`) | Dandelions and roses in the long grass. | ground, 48; follows the ground, only on grass |
| Wood and plants | Fairy ring (`fairy_ring`) | A ring of mushrooms in the grass. | ground, 256; a flat ring that follows the ground, on grass or mycelium |
| Wood and plants | Grassy knoll (`grassy_knoll`) | A low grassy hummock. | ground, 72; dirt with a grass top (new `top`) |
| Snow and ice | Ice spike (`ice_spike`) | A spike of ice thrust up through the snow. | ground, 40, clusters of 1-4; a tall spike or a short shard |
| Snow and ice | Snowdrift (`snowdrift`) | Snow heaped up by the wind. | ground, 32 |
| Snow and ice | Snowy boulder (`snowy_boulder`) | A boulder with a cap of old snow. | ground, 40; snow `top` |
| Snow and ice | Ice floe (`ice_floe`) | A sheet of ice adrift on open water. | floating 0 over water at least 3 deep, 24, clusters of 1-4 |
| Caves | Stalagmites (`stalagmites`) | Stone teeth grown up from a cave floor. | cave floor, 24, clusters of 2-5 |
| Caves | Stalactites (`stalactites`) | Stone teeth hanging from a cave roof. | cave ceiling, 24, clusters of 2-5 |
| Caves | Cave column (`cave_column`) | A pillar joining floor and roof in a low cave. | cave floor, 64; fills the air only, so it ends at the roof (a cave over 17 high leaves it short) |
| Caves | Cave rubble (`cave_rubble`) | Loose stone fallen from a cave roof. | cave floor, 28 |
| Caves | Cave mushrooms (`cave_mushrooms`) | Mushrooms growing in the dark. | cave floor, 32, clusters of 3-7 single mushrooms |
| Water | Sea-floor rocks (`sea_floor_rocks`) | Rocks on the sea bed. | sea floor, 20 |
| Water | Sea stack (`sea_stack`) | A pillar of rock standing off the shore. | sea floor under 3-8 of water, 96; rises about 16 |
| Water | Sunken log (`sunken_log`) | A waterlogged trunk on the sea bed. | sea floor under 2-10 of water, 40 |
| Ruins | Ruined wall (`ruined_wall`) | The last courses of an old stone brick wall. | ground, 200; a wall or a corner, breached and eroded |
| Ruins | Cairn (`cairn`) | A small heap of stones left to mark the way. | ground, 160; sometimes a cobblestone wall post on top |

### Capabilities added for the library

- **`torus` primitive** ("Ring"): a ring round `axis`; the size along the axis is the tube's thickness, the other two the outer
  diameters. Flat (axis y) it is a ring on the ground; on edge with its centre at the ground the upper half is an arch.
- **`top` on a primitive** (a mix, empty = none): a block of that primitive with nothing over it in the finished copy (after the turn,
  the mirror and the erosion) becomes one of the mix; block 0 keeps the block. Grass on a mound, snow on a rock. On a hanging copy it
  is the face that points down. The same material rules apply as for `material`.
- **`drape` / `drape_on` on the placement** ("Follow the ground"): every column of the copy is moved to the ground of its own column,
  found in the chunk being written (the first block that is not air, water or a plant, looking down from 6 above the anchor's ground
  to 6 below). A column with no ground in that range, with a ground block not in `drape_on` (when given), or under water for a
  feature that avoids water, is left out. Surface and sea floor only. It reads only the column it writes, as it is when the copy is
  painted (the terrain plus the copies before it in the lattice order), so it is the same whichever chunk is made first.
- All three are additive fields that are left out of the document at their defaults: old documents and hashes are unchanged, and no
  generator `Random` is drawn.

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
