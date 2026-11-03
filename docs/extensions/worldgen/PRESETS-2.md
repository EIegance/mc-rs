# World gen presets 2, the layers model and the Studio rework (plan, 2026-11-01)

The user's requests of 2026-11-01 (today's priority), in order: (1) a Cliffs of Dover coast, (2) a rare Grand Teton style range next
to a calm valley, snow then ice on the highest peaks, (3) a rare volcano (fertile surroundings, stone peak, hollow with ledges of
life, lava deep down), (4) rare multi-biome **regions**, one of them Beta 1.7.3 terrain, (5) a mesa frontier region, (6) more ideas
of our own, (7) Studio tools and vanilla-based custom trees where needed, (8) a faster (Vulkan, GPU) and friendlier Studio.
Added the same day: (9) a production-app Studio UI (Photoshop-like docked panels, dark theme, not the Minecraft look) and (10)
**layers instead of the node graph**.

Sections: 1 shared rules, 2 the layers model (replaces WG-T2's graph), 3 new engine features (deliverable c), 4 the requested
recipes (a), 5 our own biomes and cave presets (b), 6 the Studio (d), 7 slices (e), 8 decisions and questions.

Ids used below: blocks are 1.6.4 ids (`159:1` = stained clay, orange). Heights assume sea level 63 (water top y 62) and a 256-high
world unless "tall" (512) is said. "Custom biome" = a `BandBiome` with an id from 40 up (WG-F1).

## 1. Shared rules (exactness)

- **Data, not code.** Every new key is optional, lives in `mc-worldgen-config`, leaves the document and the content hash while
  absent / default. The vanilla hash `15e51225ee32624c`, every row of `worldgen_frozen.txt` and the F2 / CAVES2 / T2 / T3 pins stay
  as they are. New features only, so `ENGINE_VERSION` stays 1; each new preset gets its own frozen rows (`WORLDGEN_BLESS=1`, new rows only).
- **No vanilla draw moves.** New features never draw from the generator `JavaRandom` or `World.random`. Every procedural choice is a
  SplitMix64 hash of `(world seed, owner id, index, lattice cell)` (the WG-T3 rule). The one exception is the Beta 1.7.3 generator
  (3.8), which owns private `JavaRandom`s seeded exactly as b1.7.3 seeds them and is never reached by a vanilla config.
- **Chunk independent.** Every new field (regions, ocean distance, formations, strata, volcano cavity) is a pure function of world
  coordinates, built per tile with a margin like `overworld/interior.rs`. Test for each: a chunk made in two different windows /
  orders is byte-identical.
- **Studio = server.** The Studio links `mc-core`; `exactness_fuzz.rs` draws random layers, regions, formations, strata and trees.
- **Vanilla biomes untouched.** New decoration only runs in custom biomes; a custom tree with default parameters makes the same
  blocks and the same `Random` draws as its vanilla generator (test over 10 000 seeds per tree).
- **Extension off = vanilla.** Everything sits under the existing worldgen extension setting; no new game setting. The Studio is a
  tool, not the game: its UI and renderer choices need no settings row.

## 2. The layers model (replaces the WG-T2 node graph)

The user prefers image-editor layers to nodes. A **layer stack** is an ordered list; each layer computes a value per column (terrain),
per block (caves) or picks blocks (surface), and is combined with the stack below it.

```
TerrainLayer { name, visible: bool, kind: LayerKind, blend: Blend, strength: f32 (0..=1, or -1..=1 for add),
               masks: Vec<Mask>, mask_mode: Multiply | Min | Max, invert: bool, feather: f32 (blocks), salt: u32 }
Blend  = Add | Subtract | Multiply | Max | Min | Replace (lerp to the layer value by strength x mask) | Screen (1-(1-a)(1-b), 0..1 values)
Mask   = Biome { ids, share: bool } | Height { min, max, fade } | Slope { min, max } | Noise { scale, octaves, threshold, fade }
       | Interior { start, full } | OceanDistance { min, max, fade } | Region { field, min, max, fade } | Painted { stamp }
LayerKind (terrain, output = blocks of height offset unless said):
  Noise { shape: plain|ridged|billow, scale, octaves, amplitude }     Curve { input, points, smooth }  (input: noise, y, interior,
  Terraces { step, smoothness }  Cliffs { scale, height, threshold,   ocean distance, region radial / axis / along / edge, height so far)
  sharpness }  Rise (InteriorRise)  Peak { y }  Overhang { amount }   Stamps (a StampScatter list)   Cone (3.6)   Plateau (3.7)
  LegacyGraph { graph }  (an old WG-T2 graph, evaluated as before; shown as one layer)
```

- **Biome stack**: `BandBiome.layers` (terrain). **Cave stack**: the recipe of an extra carver (`ExtraCarver.recipe` is already a
  stack of `NoiseLayer`s with a `Combine`: it becomes `CaveLayer` = `NoiseLayer` + the masks above + visibility; carve where > 0).
  **Surface stack**: `surface_rules` shown as layers, top layer wins (it is already first-match-wins, top = first).
  **World stack**: the global terrain (`terrain.*` knobs as one "Base terrain" layer, read-only kind) + regions (3.1) in rarity order.
- **One evaluator.** The stack compiles into the existing register program of `mc-core/src/overworld/graph_terrain.rs` (each layer =
  its kind's ops, its mask ops, one blend op into an accumulator). Speed and the graph's exactness tests carry over.
- **Migration (one way, no data loss).**
  1. Classic `shaping` -> layers in the order `Shaping::apply_terms` runs them (the same order `Graph::from_shaping` uses): bit-identical
     chunks, tested by the existing from_shaping fuzz pointed at the converter.
  2. A graph -> layers when it is a chain (every node has one consumer, terms joined by add / mul / max / min into one accumulator,
     masks multiplied in): exact by construction; otherwise one `LegacyGraph` layer (the graph runs as today).
  3. The document keeps loading `shaping` and `graph` keys for ever (stored world versions are frozen and are never rewritten); the
     Studio converts a draft when it is opened for editing and saves `layers`. Packs with graphs keep loading.
  4. Removed after ST-LAYERS-UI lands: `world-studio/src/graph_ui.rs` (1 336 lines), its canvas, thumbnails and the Graph tab. Kept:
     `mc-worldgen-config/src/graph.rs` (data type, `LegacyGraph`, validator) and the evaluator, which layers compile to.
- **Hidden layers** stay in the document (`visible: false`) and are skipped by the compiler; the hash includes them (a hidden layer is
  an edit). Solo (Alt+click the eye) is Studio-only state.

## 3. New engine features (deliverable c)

| id | feature | where | exactness rule |
|---|---|---|---|
| 3.1 | Region layer | `layers.regions`, `mc-core/src/overworld/regions.rs`, `biome_layer.rs` Kind::Region | no regions = no layer object |
| 3.2 | Distance fields to a biome set (ocean distance) | generalise `interior.rs` | built only when a layer / rule reads it |
| 3.3 | Shore variants with width | `layers.shore_variants` | absent = vanilla Shore layer |
| 3.4 | Surface rules v2 + strata + block metadata | `shaping.rs` rules, new `strata`, `RawChunk.meta` | no meta plane unless a rule uses meta |
| 3.5 | Formations (pillars, stacks, arches, buttes, hoodoos, boulders) | new `overworld/formations.rs`, raw pass | pure placement, chunk-local writes |
| 3.6 | Volcano anchor (cone, crater, hollow, ledges, lava) | layer kind `Cone` + carver kind `Cavity` | region-anchored, pure |
| 3.7 | Plateau / mesa terraces with clay bands | layer kind `Plateau` + strata | pure |
| 3.8 | Beta 1.7.3 terrain mode | new `mc-core/src/beta/` | own `JavaRandom`s, parity tested vs the b1.7.3 jar |
| 3.9 | Custom trees and foliage | `decoration.rs` `trees`, `mc-core/src/tree.rs` | default params = vanilla draws |
| 3.10 | Cave-floor placement + new features (melon, boulder, fallen log) | `decoration.rs`, `populate.rs` | custom biomes only |

### 3.1 Region layer (rare multi-biome regions)

```
RegionDef { name, spacing: u32 (blocks, 1024..=16384), chance: f64, radius: [min, max] (blocks), shape: Round | Ellipse { ratio } | Blob,
            wobble: { scale, amount } (edge noise, fraction of radius), edge: u32 (blocks of feather, 16..=256),
            allow: { land_fraction_min: f64, climate: Any | Temperate | Cold, not_within: u32 (blocks of another region) },
            interior: Interior, keep_rivers: bool, edge_biome: Option<{ biome, width }> }
Interior = Voronoi { cells: u32, biomes: [(id, weight)] }              (jittered Voronoi of the region, pure hash per cell)
         | Rings { rings: [(id, from 0..1, to 0..1)], wobble }          (by radial distance; volcano, oasis)
         | Ridge { length: [min,max], bands: [(id, from, to)] (signed axis distance, blocks), taper } (a range with a valley on one side)
         | Stack { table: [(id, weight)], zooms: i32, hills: [(parent, child, odds)] } (a private GenLayer stack seeded by the region)
         | Beta { y_shift: i32, structures: bool }                      (3.8)
```

- **Placement**: one candidate per `spacing` lattice cell (SplitMix64 of seed, region index, cell); centre jittered inside the cell
  so no two candidates of one region overlap; `chance` per cell; radius and axis angle drawn; `not_within` resolved by region index
  order (an earlier region wins). The land test samples the vanilla stack's `smooth` branch at the centre and 8 points at 0.7 radius
  (a pure query: GenLayer output is a function of coordinates). Rarity is shown in the Studio rarity simulator (`rarity_ui.rs`):
  regions per 10 km x 10 km, mean distance to the nearest.
- **Where in the stack**: `Kind::Region(smooth, river, regions)` right before `OceanRiverMixer` (the 4-block noise-biome grid used by
  both the density and the voronoi zoom, so terrain and block biomes agree). Inside the mask the region's biome replaces the vanilla
  one; `keep_rivers` lets the river branch still cut (the valley keeps its river); otherwise the region's ids join the mixer's keep list
  (as ocean-parent rare variants do). `Beta` overrides the block-resolution biomes after the voronoi zoom too (beta biomes are per block).
- **Region fields** for layers and masks (per column, f32, pure): `radial` (0 centre .. 1 edge), `edge` (blocks to the edge),
  `axis` (signed distance to the ridge line), `along` (0..1 along it), `inside` (feathered 0..1 mask).
- **Edge blending**: biome edges blend through the existing wide kernel (`blend_radius` up to 64 on the region's biomes) plus the
  optional `edge_biome` ring; a Beta interior blends its density with the 1.6.4 density at the 5x17x5 grid corners by `inside`.
- Pitfalls: vanilla shores / hills already ran, so a region's own ocean edges get no beach unless it names a shore; a region biome
  must not be a vanilla id that the river mixer special-cases (ocean 0, mushroom 14/15).

### 3.2 Distance fields

`interior.rs` today: distance to the nearest column of a *different* biome. Generalise to `DistanceField { to: BiomeSet, cap }`
(sets: `ocean` = 0 + 24 if present, `land`, `river`, an explicit id list). Same tiles, same Felzenszwalb passes, cached per set.
Readers: the `OceanDistance` mask and curve input, shore variant width, formation filters, surface rules (`ocean_distance` min/max).

### 3.3 Shore variants (cliffs keyed to the ocean)

```
ShoreVariant { biome, replaces: [16 beach (default)], parents: [land ids behind the coast], segment: { scale, threshold, taper },
               width: [min, max] (blocks inland from the water), deep_only: bool }
```

A pure low-frequency noise along the coast picks segments (`noise > threshold`, `taper` = the band where the cliff height eases to 0
so a cliff ends in a beach, never a wall). Columns of the segment within `width` of the ocean (3.2) become the variant, so the biome
holds the cliff top and the downland behind it, not only the vanilla 1-cell beach strip. Applied after Shore, before Smooth.

### 3.4 Surface rules v2, strata, metadata

- `SurfaceRule` gains (all optional): `top_meta`, `filler_meta`, `depth` (filler thickness), `y_jitter: NoiseTerm` (wobbles
  `min_y`/`max_y`, so a snow line is ragged), `ocean_distance` min/max, `snow_layer: bool` (a 78 layer on top), `under_water` top.
  The existing min/max y, slope, depth, noise stay. Rule order = layer order.
- `strata: Vec<Strata>` on a custom biome: replace stone (1) between `min_y` and `max_y` with a repeating band list
  `[(block, meta, thickness)]`, offset by `tilt` (blocks per 100) and a wobble `NoiseTerm`; `shuffle: bool` draws a per-world band
  order from the seed (the 1.7 mesa idea, our own code). Used for chalk faces, mesa clay, volcanic layers.
- `RawChunk.meta: Option<Box<[u8]>>` (nibbles, created only when a rule or stratum names a meta), carried into the chunk build. Raw
  chunks of vanilla and of every existing config stay `meta: None` (test).

### 3.5 Formations

Block-resolution shapes written in the raw pass after the density fill, before surfaces (so surfaces dress their tops):

```
Formation { kind: Pillar | Spire | Arch | Butte | Hoodoo | Boulder, spacing, chance, radius: [a,b], height: [a,b] (top y or above ground),
            taper, noise: { scale, amount }, material: Stone | Strata | Block(id, meta), top: Option<(top, filler)>,
            filter: { biomes, ocean_distance: [a,b], depth: [a,b], ground_y: [a,b], slope_max } }
```

Placement as stamps (pure lattice); the ground level under a candidate comes from the density grid corners of the column (no
neighbour chunk needed), so the result is chunk independent. Shapes are SDFs evaluated only in the formation's bounding box. A
`Hoodoo` is a pillar with a wider cap; an `Arch` is two pillars and a curved bridge (rare). Boulders use 1.7's blob idea (a few
overlapping balls) with mossy cobble 48.

### 3.6 Volcano anchor

- `LayerKind::Cone { radius: [a,b], height: [a,b], profile: f32 (concavity, 1.2..=2.5), rim: { radius, width }, crater_depth, gullies:
  { count, depth } }`: placed at the region centre (a Rings interior), `h(r) = H (1 - r/R)^profile` + a rim bump - crater bowl +
  radial gullies (angular noise).
- Carver kind `Cavity { anchor: region, top: crater floor, bottom_y, radius_top, radius_max, wall_min: 12, ledges: { count: [3,5],
  depth: [4,9], thickness: [2,3], gaps }, lava: { level: bottom+4..+8, crust: 49 chance } }`: a bell-shaped hollow under the crater,
  never closer than `wall_min` to the outer slope; ledges are annular shelves left solid (gaps by angular noise); cells below the lava
  level are still lava (11), a 1-in-3 obsidian crust where lava touches the wall.
- Ledges get grass (2) on top and dirt (3) below by cave face rules (`CaveRule` floor), decoration by `Placement::CaveFloor` (3.10).
  Grass on a dark ledge survives (it only dies under an opaque block). Pitfall: lava sets fire to flammable blocks above it; the
  placement refuses tall grass / shrubs within 10 blocks above the lava level.

### 3.7 Plateau (mesa terraces)

`LayerKind::Plateau { level: [a,b], steps: [(height, width)], cliff_sharpness, erosion: NoiseTerm }`: lifts the ground to a flat top
with stepped flanks (a terrace profile across the plateau's own interior distance, not across all heights like `Terraces`), the
erosion noise cuts canyons into it. Strata (3.4) colour the faces.

### 3.8 Beta 1.7.3 terrain mode

There is no b1.7.3 source in the repo. Slice BETA-0 fetches the b1.7.3 server jar from Mojang's public version manifest into
`reference/beta173/` (never committed, like the 1.6.4 jar), decompiles it for reading, writes `docs/extensions/worldgen/BETA173.md`
(formulas, noise construction order, draw order) and a Java harness `tools/oracle_beta/` that dumps raw and populated chunks.
Goldens go to `oracle/golden/beta173/` (never committed). Modern Beta (BlueStaggo, license LGPL-3.0, to verify) and other beta
generator mods are read for ideas only; no code is copied.

What the port contains (from the b1.7.3 generator; BETA173.md is the source of truth):
- Noise: the `ChunkProviderGenerate` octave sets created from one `Random(seed)` in b1.7.3's order (two 16-octave limit noises, the
  8-octave main noise, the 4-octave sand/gravel and stone-depth noises, the 10-octave scale and 16-octave depth noises, the 8-octave
  tree noise).
- Climate: `WorldChunkManager`'s simplex temperature (seed x 9871), humidity (seed x 39811) and mix (seed x 543321) noises, the
  per-column combination formula, and the 64 x 64 `BiomeGenBase` lookup table (tundra, taiga, swampland, savanna, shrubland, forest,
  seasonal forest, rainforest, plains, desert, ice desert).
- Density 5 x 17 x 5 (cells 4 x 8 x 4, height 128) modulated by temperature x humidity; beta's surface pass (sand / gravel beaches at
  y 60-65 by noise, stone depth noise, sandstone under sand), its caves (to be checked against our `Carver` in BETA-0), no ravines.
- Population in b1.7.3's order: lakes, dungeons, clay / dirt / gravel / ores, trees by the tree noise and biome (forest 1/5 birch
  else 1/3 big oak; rainforest 1/3 big oak; taiga 1/3 pine else spruce; others 1/10 big oak), flowers, mushrooms, reeds, pumpkins,
  cacti, springs, then snow and ice by per-column temperature.
- Biomes: 11 custom biomes `beta_*` with beta's colours; v1 sends per-biome grass / foliage colours (smoothed by the client's biome
  blend option); v2 (optional, later) sends per-column beta climate so grass shades vary per column exactly like beta.
- Standalone preset `beta-1.7.3` (a region covering everything, `y_shift: 0`, water top y 63 as in beta): parity-tested against the
  goldens (raw chunks byte for byte; populated chunks with the harness's load order). Inside a region `y_shift: -1` (default) lowers
  the beta terrain one block so its sea meets ours (1.6.4 water top 62); structures off except dungeons; the chunk whose population
  centre lies in the region core runs the beta populator, the others the 1.6.4 one with the beta biomes' decorators (pure decision).

### 3.9 Custom trees and foliage (based on vanilla, nothing exotic)

```
CustomTree { name, base: Oak | BigOak | Birch | Spruce | Pine | Swamp | Jungle | JungleBush | Giant | MegaSpruce | FallenLog | Dead | Shrub,
             trunk: [min, max], log: (id, meta), leaves: (id, meta), leaf_radius, vines: bool, big: { height_limit, leaf_density,
             branch_slope }, layers (spruce cones), soil: [ids] }
```

`tree.rs` generators take a parameter struct whose `Default` is today's constants (draw order untouched). New shapes stay close to
vanilla: **tall birch** (birch 8-12), **mega spruce** (2 x 2 trunk on `GiantTreeFeature`'s frame with spruce cones), **fallen log**
(4-6 logs on their side, mossy cobble 48 or a mushroom on top 1 in 4), **dead tree** (oak trunk, 1-3 bare log branches), **shrub**
(the jungle bush with oak / spruce logs). `TreeWeight` in a biome's mix may name a custom tree. Leaves colours stay biome colours.

**Built (WG-TREES, 2026-11-01):** `decoration.custom_trees[]` (`CustomTree { name, base, weight, height, log, leaves, leaf_radius, vines,
bare, crown, radius, leaf_density, branch_slope, variant, soil }`, bases = the nine vanilla generators + huge mushroom + mega spruce,
fallen log, dead tree; tall birch and shrub are parameter sets). Every feature rule gained `tree`, `min_y` / `max_y` + `y_blend` +
`y_jitter` (tree lines), `density`, `biomes`, `slope_max`, `on`, `lava_gap` and `place: cave_floor`; `FeatureKind::Melon`. Details and
choices: `docs/decisions/pending/wg-trees.md`. Boulder waits for WG-FORM, `region_core` for WG-REGION.

### 3.10 Placements and features

`Placement::CaveFloor { region_core: bool, min_above_lava }` (scan down from a random y to the first air-over-solid within the
anchor's box), `FeatureKind::Melon` (vanilla `WorldGenMelon`), `FeatureKind::Boulder` (3.5 blob as a decoration), `FeatureKind::Tree`
with a custom tree, a `max_surface_y` / `min_surface_y` on every feature rule (tree lines).

## 4. The requested recipes (deliverable a)

### 4.1 Chalk Cliffs (Cliffs of Dover) - a coast, not a region

- **Biome** `chalk_cliffs` (id 40+, kind Plains, temp 0.7, rain 0.6, grass colour slightly paler than plains).
- **Placement**: `ShoreVariant { replaces: [16], parents: [1 plains, 4 forest, 18 forest hills, 3 extreme hills],
  segment: { scale 640, threshold 0.15, taper 0.12 }, width: [28, 44] }` (about a third of temperate coasts; never next to desert,
  jungle, swamp, snowy land).
- **Terrain layers**: (1) Curve, input ocean distance, smooth: (0, -4) (3, 14) (6, 22) (14, 26) (width, 12); strength x segment
  taper, so cliffs are 18-30 blocks above sea, "not too big"; (2) Noise billow scale 96 amp 4 (rolling downs); (3) Cliffs scale 256
  height 3 (small inland steps). `blend_radius 32` so the downs fall gently into the plains behind.
- **Surface layers** (top wins): ocean distance 0-2 and y <= 64 -> gravel / gravel (a shingle strip at the foot); slope >= 1.6 ->
  `159:0` / `159:0` (bare chalk face); default grass / dirt depth 2. **Strata** above y 58: `159:0` x 6, `159:8` x 1 (flint band),
  wobble scale 128 amp 1.5.
- **Sea stacks** (3.5): `Pillar { spacing 56, chance 0.35, radius [2,5], height top y [70, 84], taper 0.15, material Strata,
  top grass if radius >= 4, filter { ocean_distance [6, 40], depth [1, 10] } }`; `Arch` 1 in 8 of them (a Durdle Door); a
  `Spire` (radius 1-2, "the Needles") 1 in 5.
- **Wave-cut platform**: surface rule ocean distance < 18 and depth 1-6 -> stone / `159:0` floor instead of sand.
- **Decoration**: grass 14, flowers 3, no trees within 16 blocks of the edge (`min` ocean distance on the tree rule), bushes inland.

### 4.2 Grand Range (Teton style) + Calm Valley - a rare region

- **Region** `grand_range`: `spacing 4096, chance 0.3, radius [1100, 1600], land_fraction_min 0.8, Ridge { length [1600, 2600],
  bands: [(calm_valley, +260, +700), (grand_peaks, -240, +260), (alpine_foothills, -700, -240)], taper 0.2 }, keep_rivers: true,
  edge_biome: (alpine_foothills, 96)` (about one per 50 km^2; the valley is always on the steep side, as Jackson Hole is).
- **grand_peaks** (kind ExtremeHills, temp 0.2): layers (1) Curve on `axis` (signed, blocks), smooth: valley side steep:
  (+260, 0) (+200, 40) (+120, 120) (+40, 170) (0, 180); back side gentle: (-60, 165) (-140, 120) (-240, 40); (2) Multiply by Curve on
  `along`: (0, 0.2) (0.15, 1) (0.85, 1) (1, 0.2), so the range ends in shoulders; (3) Noise ridged scale 192 octaves 4 amp 70 masked by
  height > sea + 80 (crags only up high); (4) Stamps: cirque bowls (negative height stamps, amplitude -0.6) on the back side near the
  crest; (5) Terraces step 6 smoothness 0.6 masked by height < sea + 70 (benches and moraines at the foot). Normal world: peaks
  ~200-235; tall world: Peak layer to 380-440.
- **Altitude surface** (layers, top wins): **ice** `79/80` where y >= 228 (tall 330) +- jitter 10 and slope < 1.4 (only the tallest
  summits reach it); **snow** `80/80` + snow layer where y >= 175 (tall 250) +- 14 and slope < 1.6; bare **stone** where slope >= 1.3;
  **gravel** scree where slope 0.7-1.3 and y > 110; grass below. A band biome `alpine_snowfield` (snowy, temp 0.0) above the snow line
  via `BandRule { above: snow line, parents: [grand_peaks] }` makes snow fall there and keeps mobs alpine.
- **Tree line**: spruce / pine mix with `max_surface_y` 140 (tall 190), thinning (rule count by height mask) from 115.
- **alpine_foothills**: base 0.4 variation 0.5, Rise { start 0, full 300, height 50, easing EaseInOut }, spruce 60 % pine 30 % tall
  birch 10 %, ferns. Rises into the peaks over 300+ blocks: "a realistic increase, not a wall".
- **calm_valley** (kind Plains, temp 0.6, rain 0.7): base 0.05, variation 0.03, grass 18, flowers 6, a few lone big oaks and birch
  groves (1 tree attempt), water lakes 1/3 at the foot of the scarp (Jenny Lake), sugarcane 12; the river runs through it.

### 4.3 Volcano - a rare region

- **Region** `volcano`: `spacing 4096, chance 0.2, radius [480, 700], land_fraction_min 0.9, not_within 2048 (another volcano),
  Rings { (volcano, 0, 0.42), (volcanic_lowlands, 0.42, 1.0) }, keep_rivers: false`.
- **volcano**: Cone `radius [190, 280], height [105, 150] above sea (tall: [200, 320]), profile 1.7, rim radius 26 width 10,
  crater_depth 34, gullies 14 depth 5`; Noise billow scale 64 amp 3. Surface: above sea + 55 +- 10 (and every slope >= 1.1): stone /
  stone with gravel patches by noise; below grass / dirt. No special blocks on the outside.
- **Hollow**: `Cavity { top: crater floor, bottom_y 18, radius_top 14, radius_max 70, wall_min 12, ledges { count [3,5], depth [4,9],
  thickness [2,3], gaps 0.35 }, lava { level bottom + 6, crust 0.33 } }`. Ledges: grass + dirt, tall grass, ferns, shrubs, a small oak
  on wide ledges (CaveFloor, region core, 10 above lava). Daylight enters through the crater, lava lights the bottom.
- **volcanic_lowlands** ("fertile ash soil", kind Forest, temp 0.8, rain 0.8, grass colour lush): base 0.12 variation 0.2; grass 22,
  flowers 8, ferns, tree attempts 4 (big oak 30 %, oak 55 %, birch 15 %), pumpkins 1/12, melons 1/6, sugarcane 14, mushrooms x2,
  water lakes 1/3. The ring blends into whatever surrounds the region (blend radius 48).
- **Cave preset** "Lava Tubes" (5.2) is suggested with it but not part of the region.

### 4.4 Mesa Frontier - a rare region

- **Region** `frontier`: `spacing 3072, chance 0.3, radius [800, 1300], climate Temperate, Voronoi { cells 7, biomes:
  (mesa_highlands 3), (mesa_buttes 2), (frontier_valley 4), (frontier_hills 2) }, keep_rivers: true, edge_biome: (frontier_valley, 128)`.
- **Strata** (shared, `shuffle: true` per world): bands from `172`, `159:1`, `159:4`, `159:0`, `159:14`, `159:12`, `159:8`, thickness
  1-4, tilt 0.5, wobble scale 160 amp 2, from y 60 up.
- **mesa_highlands**: Plateau `level [sea+38, sea+58], steps [(6, 10), (5, 8), (8, 14)], cliff_sharpness 0.85, erosion scale 320
  amp 18` (canyons cut into the tableland); top hardened clay `172` with grass patches by noise on the flat (slope < 0.3) and a few
  oak shrubs; faces show the strata.
- **mesa_buttes**: base 0.15 variation 0.05 (scrub flat); formations `Butte { spacing 112, chance 0.6, radius [8,20], height [26,46],
  top grass }`, `Hoodoo { spacing 40, chance 0.4, radius [1,3], height [8,18] }`, both material Strata; sand top patches, dead bushes 4,
  cacti 2 on sand.
- **frontier_valley**: dry grassland (grass colour `0xBFB755`, foliage `0xAEA42A`, temp 1.0 rain 0.2, `rainy` true:
  it is not a desert), grass 20, dead bushes 2, oak shrubs, a lone oak per few chunks, coarse patches of sand / gravel, villages
  allowed (structures: village true).
- **frontier_hills**: small mountains, base 0.6 variation 0.45, peaks sea + 50-80, stone where slope >= 1.2, pines above y 100,
  spruce below, boulders 1/3 chunk.

### 4.5 Beta Lands (Beta 1.7.3) - a rare region

- **Region** `beta_lands`: `spacing 4096, chance 0.2, radius [900, 1500], land_fraction_min 0 (beta has its own seas), Beta {
  y_shift -1, structures false }, edge 128` (the density blend band). Inside: beta's own biomes, oceans, beaches, overhangs, trees,
  snowy taigas and tundras; no rivers, ravines, villages, strongholds or mineshafts (none existed in beta); dungeons yes.
- The same generator as the standalone `beta-1.7.3` preset (3.8), so the region's terrain is beta's terrain shifted one block.

## 5. Our own ideas (deliverable b)

| biome | where | recipe (our knobs) |
|---|---|---|
| **Wildflower Meadow** | sub-biome of plains (1 in 6), and the high benches of the Grand Range | base 0.15 var 0.05, grass 24, flowers 14 (rose / dandelion), lone big oaks 0.1; surface default |
| **Birch Highlands** | rare variant of forest hills, temperate | base 0.45 var 0.35, Noise billow 128 amp 10, tall birch 70 % birch 30 %, ferns, rocky knolls (Boulder 1/2 chunk) |
| **Bayou** | rare variant next to swamps | base -0.15 var 0.05, Terraces step 2 smooth 0.2 masked near sea (channels and islands), swamp oak + vines, lily pads 6, sugarcane 20, clay patches 4, grass colour swamp |
| **Karst Spires** | rare variant of plains / forest | rolling grass with Spire formations (r 2-4, h 14-30, stone with `48` near the base), sinkholes = Shafts carver at surface 1/4 chunk, small ponds |
| **Old-Growth Taiga** | sub-biome of taiga | mega spruce 40 % spruce 40 % pine 20 %, mossy boulders 1 per chunk, fallen logs, ferns 20, dirt patches; snowy variant in cold climate |
| **Tidal Shoals** | shore variant on warm coasts (replaces beach, width 24, also 40 blocks of shallow sea) | Curve on ocean distance keeps the floor at -1..-3 with sandbars (billow scale 48, amp 3); sand / clay / gravel floors, sugarcane on the bars |
| **Glacier Coast** | shore variant of snowy coasts | ice cliffs: Curve on ocean distance (0, 4) (4, 16) (20, 22); strata `79` above sea with `80` bands; icebergs = Pillar formations of ice in frozen ocean, snow layer tops |
| **Salt Flats** | rare variant of desert | base 0.02 var 0.0, a perfectly flat `159:0` top over sand with thin clay cracks (surface noise rule `82`), dead bushes 1, a dry lake rim of sandstone terraces |
| **Fjordland** (region) | rare, cold, coastal (`land_fraction_min 0.5`) | Voronoi of snowy taiga mountains (base 0.9) cut by inlets: a ridged Noise layer with negative amplitude reaching 30 below sea, masked by ocean distance < 300; cliffs where slope > 1.4; the sea fills the inlets |

**Cave presets** (one entry each in `CAVE_PRESETS`, surface carvers, vanilla caves kept):
1. **Lush Grottos**: cheese caverns y 30-55 (rare, size 0.7), a sinkhole shaft to the surface over 1 in 3, water pools (fluid zone
   water below their floor + 2), floor rule grass + tall grass / ferns where sky light reaches (CaveFloor), walls mossy cobble 48
   (chance 0.3), clay under the pools.
2. **Lava Tubes**: tube networks y 12-40, round, 3-5 wide, long; floor rule gravel, a 1-wide lava trickle in 1 in 4 tubes (fluid zone
   lava, level = floor), obsidian 49 where it meets water, walls stay stone (no basalt in 1.6.4).
3. **Echoing Chasms**: few but deep rifts (deep and narrow, 1 in 40 chunks, 60-90 tall), ledges by noise, water springs on the walls
   x4, vanilla mineshafts like to cross them; ravines off.

**Built (WG-PRESETS-B, 2026-11-02):** presets `more-biomes` (the eight land / coast biomes of the table, without the Fjordland region), `fjordland` (the region),
`lush-grottos`, `lava-tubes`, `echoing-chasms` (also rows of `CAVE_PRESETS`, surface and deep pages) and `wonders-plus` / `wonders-plus-tall` (Wonders with all of it; Wonders
itself stays frozen). Code `mc-worldgen-config/src/presets/{extra,fjord}.rs`; what differs from the table and why: `docs/decisions/pending/wg-presets-b.md`.

## 6. The World Studio (deliverable d)

### 6.1 Production-app UI (replaces the Minecraft-styled shell)

- **Look**: dark neutral theme (bg `#1E1E1E`, panels `#252526`, raised `#2D2D30`, borders `#3C3C3C`, text `#D4D4D4`, accent `#3D8EE6`,
  warnings `#E5A50A`), egui default font at 13 px, compact rows, monochrome icons; no banner, no Minecraft font or textures in the
  chrome (they stay in the viewport).
- **Layout** (egui_dock, MIT / Apache, a version matching egui 0.36): menu bar (File, Edit, View, World, Biome, Layer, Window, Help),
  a thin options bar for the active tool, **Tools** strip (left: Orbit / fly, Probe (eyedropper: click terrain -> biome, height,
  block, the layers that moved it), Sculpt (raise / lower / smooth / flatten into a Painted mask or stamp), Stamp place, Region place
  (test bed), Measure, Section cut), **Document** panel (tree: World -> Climate and biomes, Regions, Base terrain, Caves, Ores,
  Decoration, Structures; Biomes -> one node per biome with Layers / Surface / Decoration / Spawns; Content -> Entities, Loot,
  Structures, Textures), centre **Viewport** with tabs 3D / Map / Section / Split, right **Layers** panel (the stack of the selected
  node: eye, lock, name, blend mode, strength slider, mask thumbnails; drag to reorder; Add layer menu by kind; group layers), right
  **Properties** inspector (the selected layer or node: plain-language rows, Advanced fold), bottom **History**, **Problems**,
  **Library** (presets, stamps, trees, biomes; drag into the stack) as tabs, **status bar** (seed, cursor x / y / z, biome, region,
  generation progress, CPU / GPU frame ms).
- **Workspaces**: Essentials (default: Document, Viewport, Layers, Properties), Terrain, Caves, Content; saved per user; Window ->
  Reset workspace. Panels float, dock, collapse to icons.
- **Shortcuts** (Photoshop-like where they map): V orbit, I probe, B sculpt, S stamp, R region, M measure, Ctrl+J duplicate layer,
  Ctrl+G group, Ctrl+E merge down (a merged pair of curves / noises becomes one layer when exact, else refused), Alt+click eye solo,
  [ ] brush size, Ctrl+Z / Ctrl+Shift+Z, Ctrl+Alt+Z history step, Ctrl+F search, Tab hide panels, F1 help, F5 regenerate.
- The old 11 pages become inspector content of document nodes (the vanilla tweak rows stay schema-driven, `Spec` with `unit`,
  `effect`, `tip`: the test that every field has a tip stays).

### 6.2 New-user friendliness

- **Start screen**: New from a preset gallery (thumbnail + one line each: Vanilla, Tall Mountains, Chalk Coasts, Grand Range, Volcanoes,
  Frontier, Beta Lands, "Wonders" = all regions), Open world, Open pack, recent files.
- **Plain labels** with the technical name in the tooltip ("Mountain height" / `peak_height`); units on every row; Advanced rows
  hidden by default per inspector.
- **"What does this do?"**: hover a row and press F1 (or the ? icon): a strip of three 96 x 96-block terrain thumbnails at the low,
  current and high value, made by the real generator (terrain stage only, cached per row) plus the tooltip text.
- **Guided tour** (6 coach marks, once; Help -> Tour): pick a preset, look around, select a biome, change a layer, watch the preview,
  export / apply.
- **Undo / redo** with a History panel (the `Op` log exists), autosave of drafts, "Changed only" filter, search over every row.
- **Problems** panel with a fix-it button per problem where one exists (e.g. "peak above max height -> raise max height").

### 6.3 Renderer and speed (Vulkan, GPU)

- **Host**: winit + egui-winit, egui painted by a small Vulkan painter (in `render-vk/src/studio/`, or the egui-ash-renderer crate if
  its license (MIT / Apache, to verify) and egui version fit); the app's UI code is backend-agnostic (`fn ui(&mut self, ctx)`), so a
  machine without Vulkan falls back to the current eframe / glow path (`gl3d.rs` kept as the fallback viewport behind a `Viewport3D`
  trait).
- **Near terrain** (up to 32 x 32 chunks): meshed on worker threads (`mesh.rs`), uploaded through render-vk's allocator, drawn with its
  GPU culling and indirect draws (`terrain/gpucull.rs`), texture array with mips (exists), MSAA / TAA / FXAA, fog, sky, grade (port ST-2's
  passes).
- **Far field** (to 4 km): a GPU clipmap heightfield fed by per-chunk heights and top colours (6.4), normals, hillshade and biome tint
  computed in shaders; nothing is meshed.
- **Cave x-ray / ore view**: a sparse brick volume (8-bit classes: carved, fluid, ore kind) ray-marched in a fragment shader, instead
  of meshing every cave face; updates per chunk upload (~4 KB per brick).
- **Generation stays on the CPU and exact.** The generator's f64 Java noise cannot be reproduced in f32 shaders and f64 is missing or
  slow on integrated GPUs; a GPU approximation would show terrain the server never makes. The GPU does everything that is visual.

### 6.4 Regeneration speed

- **Dirty regions**: an edit of a biome's layers or a region reruns only the chunks where that biome / region has a share (from the
  cached biome map + blend radius); stage keys (base / carve / population) exist and stay.
- **Far tiles**: terrain heights from the density grid corners only (exact at every 4th column, interpolated between), no fill,
  no surfaces: ~0.15 ms per chunk.
- **Scheduler**: all cores, work-stealing, nearest-the-camera first, epochs cancel stale work (exists, extended to far tiles).
- **Targets** (8-thread PC, weak iGPU for the GPU numbers): idle = no redraw; UI frame <= 4 ms CPU; viewport <= 6 ms GPU at 1920 x 1080
  (32 x 32 chunks + 4 km far field); first changed pixels <= 50 ms after a slider move; 16 x 16 chunks terrain + caves <= 120 ms;
  32 x 32 <= 400 ms; decoration of 16 x 16 <= 2 s; far field 4 km <= 1 s; map 256 x 256 chunks <= 300 ms. Measured by a new
  `studio_bench` example and the `MC_STUDIO_FRAMELOG` overlay.

## 7. Slices (deliverable e)

Sizes: S < 1 day of agent work, M 1-3, L more. "Files" lists what a slice owns so parallel worktrees do not collide; a shared file is
named with the part each slice touches. All slices run `preland.py --quick` and keep the exactness tests of section 1 green.

| # | id | slice | size | needs | files (owned) | tests that keep exactness |
|---|---|---|---|---|---|---|
| 1 | WG-LAYERS | Layers model (2): config types, validator, canonical, compile to the register program, converters shaping -> layers, graph -> layers / LegacyGraph, cave recipes as cave layers | L | - | config `layers.rs` (new), `graph.rs` (converter), `types.rs` (BandBiome field), `caves.rs` (recipe type); mc-core `overworld/graph_terrain.rs`, new `overworld/layers.rs` | converted shaping / graph = same chunks (fuzz 500 configs); vanilla hash + all frozen rows unchanged; hidden layer = skipped |
| 2 | ST-SHELL | Production-app shell (6.1 minus the layers editor): theme, egui_dock layout, menus, tools strip, document tree, inspector from the schema, status bar, workspaces, shortcuts, start screen + preset gallery | L | - | world-studio `main.rs`, `shell.rs`, `side*.rs`, `ui_pages.rs`, new `dock.rs`, `theme.rs`, `inspector.rs`, `start.rs` | existing studio tests; every field has tip + unit; screenshot set |
| 3 | WG-SURF2 | Surface rules v2, strata, meta plane (3.4), distance fields (3.2) | M | - | config new `surface2.rs`, `shaping.rs` (SurfaceRule fields only); mc-core new `overworld/surface2.rs`, `overworld/interior.rs`, `overworld.rs` (surface hook, `RawChunk.meta`) | vanilla raw chunks `meta: None`; existing F2 rules hash unchanged; ocean distance chunk-independence |
| 4 | WG-BETA-0 | b1.7.3 reference: jar fetch to `reference/beta173/`, decompile, `BETA173.md` spec, Java harness + goldens (raw + populated, 3 seeds x 64 chunks) | M | - | `tools/oracle_beta/`, `docs/extensions/worldgen/BETA173.md` | harness determinism (two runs identical) |
| 5 | WG-REGION | Region layer (3.1) with Voronoi / Rings / Ridge / Stack interiors, region fields as masks and curve inputs, shore variants (3.3), rarity simulator rows | L | 1, 3 | config new `regions.rs`, `types.rs` (LayerConfig fields); mc-core `biome_layer.rs`, new `overworld/regions.rs`; studio `rarity_ui.rs` | no regions = vanilla stack object-identical; region fields equal from any window; rarity within 10 % of the expected rate over 100 seeds |
| 6 | WG-FORM | Formations (3.5) in the raw pass | M | 3 | config new `formations.rs`; mc-core new `overworld/formations.rs`, `overworld.rs` (one call after the fill) | chunk-independence; no formations = raw bytes unchanged |
| 7 | WG-TREES | Custom trees (3.9) + placements / features (3.10) | M | - | config `decoration.rs`; mc-core `tree.rs`, `feature.rs`, `populate.rs` (ext branch only) | default params = vanilla blocks + draws (10 000 seeds per tree); vanilla population goldens |
| 8 | WG-BETA-1 | Beta generator (3.8) standalone preset `beta-1.7.3` | L | 4 | mc-core new `beta/` (climate, density, surface, caves, populate), `presets.rs` (one entry) | raw chunks = b1.7.3 goldens byte for byte; populated = goldens in the harness order |
| 9 | ST-LAYERS-UI | Layers panel + mask editing + "what does this do" strips + graph migration prompt; delete `graph_ui.rs` and the Graph tab | M | 1, 2 | world-studio new `layers_panel.rs`, `knob_preview.rs`; delete `graph_ui.rs`; `caves_ui.rs`, `interior_ui.rs` (move to inspector) | a graph document opens, converts, regenerates the same chunks; undo of every layer op |
| 10 | WG-VOLC | Volcano anchor: Cone layer kind + Cavity carver + ledge decoration (3.6) | M | 1, 5, 7 | config `layers.rs` (Cone kind), `caves.rs` (Cavity kind); mc-core `overworld/extra_carvers.rs` (Cavity), `overworld/layers.rs` (Cone) | chunk-independence of the cavity; nothing within 10 above lava is flammable |
| 11 | WG-BETA-2 | Beta interior of regions: y shift, density blend at the edge, block-resolution biomes, populator choice | M | 5, 8 | mc-core `beta/region.rs`, `overworld/regions.rs` (Beta arm) | `beta-1.7.3` goldens still identical; edge band continuous (no step > 1 block at the grid corners) |
| 12 | WG-PRESETS-A | The requested presets: Chalk Coasts (4.1), Grand Range (4.2), Volcanoes (4.3), Frontier (4.4), Beta Lands (4.5), plus Plateau (3.7) | M | 3, 5, 6, 7, 10, 11 | config `presets.rs`, `layers.rs` (Plateau kind), new `presets/*.json`; mc-core `overworld/layers.rs` (Plateau) | new frozen rows per preset; old rows unchanged; each preset's region found within 8 km of 0,0 for the pinned seeds (Studio "jump to nearest") |
| 13 | ST-VK | Vulkan Studio host + viewport (6.3): egui painter, near terrain with GPU culling, far clipmap, volume x-ray, GL fallback | L | 2 | render-vk new `studio/`; world-studio `view3d.rs`, `gl3d.rs` (behind a trait), new `vk3d.rs` | GL fallback renders the same scene (screenshot diff); frame-time targets in the bench |
| 14 | ST-REGEN | Fast regeneration (6.4): dirty regions, far tiles from grid corners, scheduler, `studio_bench` | M | 13 (far field drawing), data side can start after 2 | world-studio `gen3d.rs`, `map.rs`, new `farfield.rs` | raw / full chunks still the generator's and the server's (existing tests); targets met |
| 15 | WG-PRESETS-B | Our biomes and cave presets (section 5) + the "Wonders" preset (all regions) | M | 12 | config `presets.rs`, `caves.rs` (`CAVE_PRESETS` rows), `presets/*.json` | new frozen rows; `apply_cave_preset("vanilla")` unchanged |
| 16 | ST-ONBOARD | New-user layer: guided tour, plain labels audit, Probe / Region-place / Measure tools, region outlines on the map, Problems fix-its | M | 9, 12 | world-studio new `tour.rs`, `tools.rs`, `map_ui.rs` (overlay), `inspector.rs` (labels) | label + tip audit test; tour state saved |

**Order and parallel lanes** (separate worktrees, owned files above):
- Wave 1 (parallel): **1 WG-LAYERS**, **2 ST-SHELL**, **3 WG-SURF2**, **4 WG-BETA-0**, **7 WG-TREES**. (1 and 3 both add one field to
  `BandBiome` in `types.rs`: different lines, merge by hand.)
- Wave 2: **5 WG-REGION** (after 1, 3), **6 WG-FORM** (after 3), **8 WG-BETA-1** (after 4), **9 ST-LAYERS-UI** (after 1, 2),
  **13 ST-VK** (after 2).
- Wave 3: **10 WG-VOLC**, **11 WG-BETA-2**, **14 ST-REGEN**.
- Wave 4: **12 WG-PRESETS-A** -> user build (`land.py --full`) -> **15 WG-PRESETS-B**, **16 ST-ONBOARD** -> user build.
- Shortcut if the user wants biomes sooner: a cut-down Chalk Coasts (no sea stacks) and Calm Valley ship right after 3 + 5 as part
  of 12; the volcano waits for 10.

## 8. Decisions (defaults used unless the user says otherwise) and questions

Decisions (also to `docs/decisions/pending/wg-presets-2.md` when slices start):
1. Regions sit right before the river mixer on the 4-block grid; rivers optional per region.
2. Layers compile to the existing graph evaluator; the graph canvas UI is removed, the graph data type stays for old files.
3. Chalk = white stained clay `159:0` with light gray `159:8` flint bands (1.6.4 has no chalk, diorite or calcite); ice caps use ice
   `79` (packed ice is 1.7, not backported).
4. Beta inside regions is shifted one block down to meet our sea; the standalone Beta preset is exact.
5. Generation stays on the CPU (exact); the GPU renders. Vulkan host with a GL fallback.
6. All new presets need no tall world; Grand Range and Volcanoes use taller numbers when `terrain.max_height` is 512.

Questions (recommendation first):
1. Region rarity: about one Grand Range / Volcano / Beta Lands per 50-80 km^2 and a Frontier per ~30 km^2 (recommended), or rarer.
2. Beta Lands grass colour: per-biome colours first (recommended), per-column beta shades in a later slice.
3. Presets: each region as its own preset plus "Wonders" with all of them (recommended), or only "Wonders".
4. Studio fallback: keep the GL viewport for PCs without Vulkan (recommended), or Vulkan only.

## 9. User answers (2026-11-01)
1. Region rarity: the recommended rates as defaults, and keep every rate configurable in the Studio.
2. Beta Lands grass colour: per-biome colours first (per-column Beta shading later).
3. Presets: each region as its own preset plus "Wonders" with all of them.
4. Studio viewport: **Vulkan only** - drop the OpenGL viewer (no GL fallback).
