# World Studio design tools: node graph, sculpted stamps, gizmos (plan, 2026-10-30)

User request (2026-10-30): "more ways to build the custom biome terrain, alongside more GUI ways of editing it, kinda like
production design programs, same for the caves." Binding answers: a SIMPLE balance of (a) a node graph (Gaea / World Machine
style), (b) sculpting in the 3D view, (c) gizmos + curves in the 3D view; "It doesn't need to be super in depth, just easy to use
with good freedom". Sculpted shapes are **scattered only**: reusable stamps the generator places procedurally (rarity, scale,
rotation), never at fixed coordinates.

**Headline.** Three tools over one rule: everything stays GenConfig data (versioned, hashed, in packs) evaluated by the same
`mc-core` code in the Studio and the server, so the preview stays byte-exact. (1) A small **node graph** (about 20 node types) that
is stored as a versioned `graph` section and evaluated directly by a compiled register program; the existing shaping terms and cave
recipe layers convert into graphs losslessly. (2) **Stamps**: sculpt a landform (heightfield) or a cave room (SDF volume) in the 3D
view, save it into the pack, scatter it per biome / per cave carver with a pure hash lattice. (3) **Gizmos + better curves**:
drag handles in the 3D view that edit the same document fields as the panels.

Builds on: WG-F2 shaping (`docs/decisions/pending/wg-f2.md`), WG-CAVES2 recipes (`wg-caves2.md`), WG-F3 curve editor
(`crates/world-studio/src/curve_ui.rs`), ST-1 shell (`shell.rs`), ST-2 3D view (`view3d.rs`, `gl3d.rs`), test bed (`Force`).

## 0. Shared rules

- **Data, not code.** New keys live in `mc-worldgen-config` (types, validation, canonical JSON, hash strip at default). Absent keys
  leave the document and the hash alone: vanilla hash `15e51225ee32624c` and the F2 / CAVES2 pins unchanged. New features only, so
  `ENGINE_VERSION` is not bumped (as CAVES2).
- **One evaluator.** The Studio links `mc-core`; node thumbnails, the 3D view and the server call the same functions. The exactness
  fuzz (`exactness_fuzz.rs`) draws random graphs, stamps and scatter lists.
- **Pure randomness.** Every procedural choice (stamp placement, rotation, scale, node seeds) is a SplitMix64 hash of
  `(world seed, biome or carver id, node id / scatter index, lattice cell)`. No `java.util.Random`, no state, no iteration-order
  dependence (nodes and scatters are evaluated in a fixed order: topological, ties by node id).
- **Extension off = vanilla.** All of this sits under the existing worldgen extension setting; no new setting.
- **The panels stay.** The graph, the gizmos and the panels all edit the same document through `Op`s, so undo, search and
  "changed only" keep working, and the three views are always in sync.

## 1. Node graph

### 1.1 Decision: evaluate the graph directly (versioned section), not compile to the old fields
Compiling a free graph back into the fixed F2 term list would allow only what the list already allows (a re-skin, no freedom).
So a biome gets either `shaping` (classic) **or** `graph`; a recipe carver gets either `layers` **or** `graph`. At config load the
graph is compiled once into a flat instruction list over f64 registers (no allocation, no dynamic dispatch per sample), with an
**interval bound** per instruction (interval arithmetic over the node ranges), so the tall-terrain early-out and the cave
"cell cannot reach above zero" skip keep working. "Convert to graph" turns the classic fields into an equivalent graph whose nodes
call the same runtime functions in the same order and precision; a test asserts byte-identical chunks for random classic configs
(every term, both CAVES2 recipe kinds). If one classic term cannot be matched exactly, it becomes a dedicated node ("Terrace
(classic)") wrapping the old function rather than an approximation.

### 1.2 Format (`BandBiome.graph`, `ExtraCarver.graph`)
```json
"graph": { "v": 1,
  "nodes": [ { "id": 1, "kind": "noise", "p": { "type": "ridged", "scale": 256, "octaves": 4, "amplitude": 40 } },
             { "id": 2, "kind": "biome_height" },
             { "id": 3, "kind": "add", "in": { "a": 2, "b": 1 } },
             { "id": 4, "kind": "out_ground", "in": { "height": 3 } } ],
  "ui": { "1": [120, 40], "2": [120, 140] } }
```
Ids are u16, stable, never reused in a graph. `ui` (node positions, collapsed state) is stripped from the hash like other
editor-only keys. Limits: 48 nodes, 8 noise nodes, 4 scatter nodes per graph; validator rejects cycles, type mismatches (a 3D value
into a 2D-only socket), unconnected required inputs.

### 1.3 Node types (the whole list for v1)
| Group | Nodes | Notes |
|---|---|---|
| Inputs | `biome_height` (column centre height before the biome's offsets), `biome_roughness`, `position` (x / y / z), `constant` | `y` makes a value 3D |
| Noise | `noise` (`type` perlin / ridged / billow, scale, octaves, amplitude, warp), `cells` (Voronoi distance, for cracked / blobby shapes) | sampled on the generator's grid and interpolated (as now); seed = hash(biome, node id) |
| Shape | `curve` (the F3 curve widget, linear or monotone cubic), `terrace` (step, smoothness), `cliff` (step at a threshold, sharpness), `remap` (in range -> out range, clamp), `ridge` / `abs`, `fade_y` (ramp in / out by y) | per sample, cheap |
| Combine | `add`, `subtract`, `multiply`, `min`, `max`, `mix` (a, b, mask 0..1) | `subtract` in caves takes only the positive part, as the recipe op |
| Masks | `height_mask` (range + falloff), `slope_mask` (finite difference of its input on the column grid), `noise_mask` (noise -> 0..1 with threshold + softness) | outputs 0..1 |
| Stamps | `scatter` (a stamp list, section 2; 2D heightfield in terrain graphs, 3D SDF in cave graphs) | |
| Outputs | terrain: `out_ground` (sockets `height` blocks, `roughness` multiplier, optional 3D `density` add, optional 3D `overhang`); caves: `out_air` (> 0 carves) | exactly one output per graph |

Terrain semantics stay F2's: the graph's `height - biome_height`, `roughness` change and density are weighted by the biome's share
of the blend kernel, so a graph changes terrain only where its biome is, and blending (`blend_radius`), `peak_height` and surface
rules stay biome fields, not nodes. Cave graphs run on the CAVES2 grid (value noise at 4 blocks, trilinear; everything after the
noise per block), inside the carver's `min_y..=max_y`, with its surface rules and band biome unchanged.

### 1.4 UI (ST-1 shell)
- The Surface biomes page and the Caves page (recipe carver) get a tab strip **Panels | Graph** in the page area. Panels stays the
  default; "Edit as graph" converts (one undo step); "Back to panels" is offered only when the graph is still a pure conversion.
- Canvas: hand-rolled egui (pan, zoom, drag nodes, drag wires, box select, delete, duplicate, right-click "add node" menu with
  search). No new dependency (egui 0.36; node-editor crates lag egui releases). Parameters of the selected node are ST-1 rows
  (unit, tooltip, reset) in a side panel, so the row widget and search cover them.
- Each node shows a 48 px thumbnail: 2D values as a greyscale heightmap of the test-bed area, 3D values as an XZ slice at the
  page's slice y (cave graphs: the CAVES2 live 2D slice). Thumbnails come from the worker pool with epochs (stale work cancelled).
- An eye toggle on any node routes **that node** to the preview dock: 2D values as a heightfield mesh with the game textures'
  average colours, 3D values in the x-ray view; off = the real chunks of the full config.
- Starter graphs in the add menu: "Mountains", "Mesa", "Islands", "Caverns + noodles" (each a few nodes).

### 1.5 Performance and exactness
- Budget: a graph doing what a classic F2 config does costs <= +10 % on the terrain stage (classic 0.372 ms/chunk); any v1 graph
  within limits <= 2x classic; a cave graph equal to a recipe <= +10 % (recipe 0.88 ms per deep chunk; deep budget 1.5 ms).
  Measured with `worldgen_bench --shaped graph` and the `wg_caves2` cost test with a graph carver.
- Thumbnails: 64 x 64 samples per node, all thumbnails of a 48-node graph < 50 ms on 8 threads.

## 2. Sculpted stamps (scatter only)

### 2.1 Format
Two kinds, binary, little endian, inside the pack as `worldgen/stamps/<name>.stamp` (512 KiB each, 64 stamps per pack) and in the
world as `<world>/worldgen/stamps/<sha256>.stamp` (content-addressed, so an old config version keeps its stamps):
- **height**: header (`MCST`, version 1, kind, w, h, cell, unit), `w x h` i16 samples (unit 1/8 block), w, h in 16..128. `cell` is
  the block spacing of a sample, **4 by default** (the generator's density grid is 4 blocks wide: finer detail would be smoothed
  away anyway; a stamp is a landform of 64..512 blocks: crater, volcano, mesa, ridge, valley). Edges feather to 0 by construction.
- **volume** (caves): `n x n x n` i8 signed distance (unit 1/4 block, negative = inside), n in 8..64, cell 1 or 2 blocks.
- **path** (caves, from section 3): up to 16 control points `(x, y, z, radius)` of a Catmull-Rom tube, stored as numbers; evaluated
  as the distance to the tube (exact, tiny).
The config references a stamp as `{ "name": "...", "sha": "<hex>" }`; the hash covers the sha, so changed bytes change the hash.
Import of a 16-bit greyscale PNG as a height stamp (export from Gaea / World Machine / any painter) is part of the format slice:
cheap, and it is the "freedom" escape hatch.

### 2.2 Scatter
A `StampScatter` entry: `stamp`, `spacing` (lattice cell in blocks, 64..2048), `chance` (0..1 per cell), `scale` range (0.5..4),
`rotation` (`any` / `quarter` / `none`), `mirror` bool, `amplitude` range (multiplies the heights; negative = inverted, a crater
from a hill), `blend` (`add` / `max` / `min`), `falloff` (blocks of extra feather). Placement: one candidate per lattice cell,
jittered inside the cell, all draws hashed from `(seed, owner id, entry index, cell)`; a chunk scans the cells within
`spacing + max footprint`. Heights are sampled bilinear in the rotated / scaled frame.
- Terrain: `BandBiome.stamps: Vec<StampScatter>` (classic biomes; applied to the height offset after the shaping terms, share
  weighted) and the graph `scatter` node (same struct; a mask input can gate it).
- Caves: a new `ExtraKind::Stamps` carver (volume or path stamps, `min_y..max_y`, vertical jitter, rotation about y, optional any
  axis) with the usual carver surface rules and band biome; and the 3D `scatter` node in cave graphs.
- Limits: 8 entries per biome / carver. Budget: one scatter entry <= +10 % on the terrain stage, a stamps carver <= 1.0 ms per deep
  chunk.

### 2.3 Sculpt mode (UI)
- New sidebar page **Stamps** in the "Biome builder" group: the library (thumbnail, kind, size, used by), New / Duplicate / Import
  PNG / Delete (refused while used), and **Sculpt**.
- Sculpt takes over the preview dock (maximised) with a brush bar: raise, lower, smooth, flatten (to the height under the first
  click), pinch (sharpen crests); radius, strength, falloff; X / Z mirror. Ray picking on the patch mesh. One stroke = one undo step.
  Start from flat, from a preset shape (cone, dome, ridge), or "grab from preview" (copies the current terrain heights under a
  chosen square).
- The patch is drawn as a smooth shaded mesh while painting (instant), and on release the test bed regenerates with the stamp
  placed once at its centre through the real generator (exact; shows what the 4-block grid makes of it).
- Cave volumes: carve / fill / smooth sphere brushes on a 32^3 or 64^3 grid shown in the x-ray view, start from a sphere, a capsule
  or a box.
- The scatter list is edited as rows on the biome / carver page, with a "preview scatter" button that shows the placements as
  markers on the 2D map.

## 3. Gizmos + curves

### 3.1 Gizmo framework (`world-studio/src/gizmo.rs`)
A `Handle { shape: Arrow(axis) | Ring | Plane | Point | Box, world_pos, path: document path, map: value <-> position }`. Handles are
projected to the screen and picked within 9 px (as `curve_ui`'s `PICK`), drawn as an overlay over the 3D view, and a drag emits
`Op::Set` on the path each frame (merged into one undo step, like the curve editor). While dragging: the handle and a ghost
(heightfield of the 2D values, or a wireframe) move at frame rate; the real preview regenerates at most every 150 ms and on release.
A **Handles** toggle sits with the ST-2 View toggles; the handles shown are those of the page in focus (the selected biome in the
test bed, or the selected carver).

### 3.2 Handles in v1
| Where | Handle | Field |
|---|---|---|
| Surface biome | vertical arrow at the test-bed centre | `base` height; with Alt: `peak_height` |
| | vertical double arrow | variation (roughness) |
| | ring on the ground round the test-bed disc | `blend_radius` |
| | stack of translucent planes | terrace `step` (drag a plane), `smoothness` with Alt |
| | horizontal lines with points at the y values | height curve with `y` input (edit the curve in the world) |
| | arrow at the cliff edge | cliff `height`, with Alt `threshold` |
| Surface rules | a gradient bar at the view's edge showing top blocks by altitude | `min_y` / `max_y` boundaries |
| Any carver | two planes | `min_y` / `max_y` |
| Cheese / sheets / recipe layer | a box sized to the noise scale, a slider plane for threshold | `scale`, `threshold` |
| Noodles / tubes | a sphere on a sample tunnel | radius / `size` |
| Graph node (selected) | the node's main parameter if it has a handle (terrace planes, height mask range planes, noise scale box) | node `p` |

### 3.3 Curves and gradients
- `curve_ui` gains: optional **monotone cubic** interpolation (`smooth: true`, default false so old curves and hashes keep their
  shape; no overshoot, so the validator's slope limit still holds), shape presets (plateau, mesa, S, valley), zoom / pan, a numeric
  box for the selected point, snapping toggle. The same widget serves the graph `curve` node.
- A **gradient** widget (a vertical bar of bands with draggable boundaries) for surface rules by altitude and for `fade_y`.
- **Path tool** (caves): click points in the 3D view (on a plane at the cursor's depth, Shift = vertical move) to draw a tube with
  a radius per point; saves a `path` stamp (section 2.1) for a stamps carver: a tunnel shape the generator then scatters.

## 4. Slices

| id | slice | size | needs | done when |
|---|---|---|---|---|
| WG-T1 | **Gizmos + curves**: `gizmo.rs`, ray / screen picking in `view3d`, handles of 3.2 (biome, rules gradient, carver rows, cave sizes), throttled preview while dragging, curve widget upgrades (monotone cubic as a new key, presets, zoom, numeric box), gradient widget | M | ST-1, ST-2 | each handle round-trips to its panel field (unit tests on the value <-> position maps); monotone curve: validator + runtime + exactness fuzz; old hashes unchanged |
| WG-T2 | **Node graph**: config types + validation + hash strip, compiler + register evaluator + interval bounds in `mc-core` (terrain hook beside `shaping.rs`, cave hook beside the recipe layers), converters classic -> graph, Studio Graph tab (canvas, add menu, rows panel, thumbnails, eye-to-preview), starter graphs | L | T1 (curve widget) | conversion byte-identical for random F2 configs and recipes; fuzz with random graphs; budget of 1.5 met in `worldgen_bench` |
| WG-T3 | **Stamps**: stamp format + store + pack entries (+ PNG import), terrain scatter (biome list + graph node), `ExtraKind::Stamps` carver + 3D node, Stamps page, sculpt mode (height + volume brushes), path tool, scatter markers on the 2D map | L | T2 (node), T1 (picking, curves) | stamp round trip byte-identical through a pack; Studio placement = server placement (fuzz); scatter is pure (same chunk, any generation order); budgets of 2.2 met |

WG-T3 status (2026-10-31, builder): built as one slice (format, store, pack entries, PNG import, terrain scatter in biomes and the graph `scatter` node,
the stamps carver and the cave `scatter` node, Stamps page, sculpt window with height / volume brushes, path tool, map markers). Open items and the
small deviations are in `docs/decisions/pending/wg-t3.md`.

Order: **T1 -> T2 -> T3**. T1 is the quickest visible win and builds the picking and curve pieces the others reuse; T3's scatter
node needs T2's graph. T3 can be split if it grows (T3a format + scatter + Stamps page with PNG import, T3b sculpt + path tool).
Each is a builder slice with `preland.py --quick`; tests are the few listed in "done when" plus Studio unit tests (studio rush).

## 5. Decisions recorded (defaults; change on request)
1. Graph = its own versioned section evaluated directly (freedom), with lossless conversion from the classic fields (exactness);
   the classic panels remain the default view.
2. Terrain stamps are heightfields at 4-block cells (the density grid's resolution); no 3D terrain stamps (arches) in v1; caves get
   3D volume and path stamps at 1-2 block cells.
3. Stamps are content-addressed in the world so config versions stay immutable; packs carry them by name.
4. All procedural draws are SplitMix64 hashes, never `Random`.
5. Hand-rolled node canvas, no new crate.
6. Gizmos edit document fields only (no gizmo-only state), so panels, undo and search stay in sync.

## 6. Questions (optional; the defaults above are used unless the user says otherwise)
1. Terrain stamp detail: landforms at 4-block resolution (as recommended) or also a finer per-block "detail" pass after the density
   grid (more expensive, a second pipeline; recommended later if wanted)?
2. Should "Graph" become the default view for new custom biomes once T2 lands (recommended: no, panels first, graph one click away)?
