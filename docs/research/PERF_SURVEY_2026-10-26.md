# Lossless performance survey, 2026-10-26 (main `413a4e16`)

Architect, after SOD-9, SOD-14, SOD-22 + 22b, SOD-11 (dropped) and PATH-PERF landed. The user's brief (2026-10-26): lossless,
Sodium / Lithium-like work for client and server; no more low-end option toggles. Every item below keeps the picture
byte-identical (or the GL call trace identical) or the server's behaviour identical.

## 1. Method

- **Client.** PC (Ryzen 9 5950X, RTX 4060 Ti), release `client --features perf-layer,vulkan` from `413a4e16`, the
  `fog_bench.py` runners (screens scenes offscreen with `MC_SCENE_FBO=1`, `MC_GPU_TIMER`, `MC_GPU_PASS`; live bench world
  places of `graph_bench.PLACES` with `MC_GFX_RENDER_DISTANCE`), all frame-log columns averaged (scratch `survey_prof.py`).
  Scenes run at the scene's 120 fps cap (wall 8.33 ms): read `cpu_total` (main thread CPU), `emu_worker_cpu` (Vulkan render
  thread) and `#gpu_us`, not the wall. Places run uncapped (wall = frame time).
- **Noise.** No other game client ran (one idle `mc_serve` since the day before). The first 720p round of the entity
  scenes was an outlier (`occl_open` main 2.61 ms against 1.55 / 1.58 in the two later runs); the tables use the later runs.
  Light-scene CPU values repeat within 5-10 %.
- **Server.** `remote.py perf --vm aws --rev 413a4e16 --rounds 1 --callgraph --phases fly crowd busy tnt` (frame pointers,
  `perf record -g`, tick thread). Stacks: `U:/mcwt/reports/perf-s-agent-a6c90dcb63defa0c4-aws-stacks/`, query with
  `perf_stacks.py`. The probe has no separate chunk-generation phase: `fly` (1 explorer) and `crowd` (8) are the
  generation / loading load.
- **Reproduce the busy scene.** `remote.py perf --vm aws --scene survey-busy --rev 413a4e16 --rounds 1 --callgraph` (the
  preset = `--phases fly crowd busy tnt`, `perfbench.SCENES`). The order matters: `busy` runs after `fly` and `crowd`, so the
  9 players stay logged in and their loaded chunks raise the mob cap; `busy` alone or before `crowd` (the `--phases busy tnt
  crowd` runs of PERF-4/5/6 and sp15) had 294 entities and ~2 ms ticks.
  Reproduced 2026-10-26 (`abdeedfc`, 1 round, `--no-profile`, aws): busy 2460 entities (the section 3 count), median 20.7 /
  mean 23.9 / p95 37.3 ms. The 2910 of SERVER_PERF section 0.1 and sp15 is from an older main (5bc5323e), not this preset.

## 2. Client: where the frame goes now

### 2.1 Light scenes, Vulkan, main thread (ms per frame)

| run | cpu | pre | cull | count | update chunks | terrain span (record) | water | block ent. | render thread |
|---|---|---|---|---|---|---|---|---|---|
| forest scene (view 8) | 0.42 | 0.05 | 0.08 | 0.04 | 0 | 0.06 (0.05) | 0.05 | 0.06-0.07 | 0.24-0.30 |
| surface view 16, spin, steady (bt 800-1000) | **0.77** | 0.045 | 0.08 | **0.10** | **0.07** (idle) | **0.24** (0.06) | **0.10** | 0.075 | 0.30 |
| surface view 16, whole run (spin + fly) | 0.87-0.90 | 0.04 | 0.08 | 0.10 | 0.14-0.15 | 0.25 | 0.11 | 0.08 | 0.30 |
| surface view 32 (2 runs) | 2.67-3.01 | 0.10-0.13 | 0.31-0.34 | **0.20** | 0.74-0.88 | **0.52-0.54** (0.09) | **0.31** | **0.39-0.47** | 0.40-0.44 |
| cave view 32 | 2.94 | 0.08 | 0.34 | 0.18 | 1.08 | **0.45** (0.05, 303 drawn) | 0.29 | **0.46** | 0.41 |

- **The per-frame scans over the whole section window are now the main-thread frame.** At view 16 the steady frame is
  0.77 ms, and about 0.53 ms of it are loops over every slot of the window or every loaded chunk: the terrain pass's loop
  over `RenderWorld::sorted` (0.18 ms: the span is 0.24 ms, the recording only 0.06 ms), the translucent passes' same loop
  (0.10), `count_render`'s `chunk_counts` (0.10, the F3 numbers), `cull` (0.08, SOD-19 already halved it) and an idle
  `updatechunks` (0.07 with nothing to compile). In the view 32 cave, 303 sections are drawn and recorded in 0.05 ms, but the
  terrain span is 0.45 ms. Each loop asks `MeshQueue::is_visible` (a `HashMap` lookup) per non-empty slot.
- **Block entities cost O(loaded chunks) per frame.** `Drawn::fill` runs twice a frame (`update_chest_shapes`,
  `render_all`): it collects and sorts the keys of every loaded chunk, sorts each chunk's block entities and reads the block.
  `spawners_to_display` walks every chunk's block entities again and builds a `HashSet`. In the view 32 cave the lap grows with
  the loaded area from 0.18 to 0.50 ms during the run (frame log by tick); vanilla only draws those within 64 blocks.
- `updatechunks` while chunks arrive (0.6-1.2 ms at view 32) is the meshing pipeline (SOD-1..4 and SOD-12 done). The idle
  0.07 ms at view 16 is not explained yet.
- GL (default renderer) light scenes: main 0.83-0.92 ms, of which clouds 0.37-0.39 ms (driver work on vanilla's call trace;
  the Vulkan emulator built the same geometry in 0.065-0.08 ms before SOD-20) and the terrain lists 0.03-0.09. GL surface view
  16: 2.4 ms (terrain lists 0.78, updatechunks 0.55, water 0.33). The GL trace must stay vanilla's, so GL gains only from the
  shared items (2.1's loops and block entities run for both renderers).

### 2.2 Entity scenes, 720p (ms per frame, second run)

| scene | Vulkan main / entities lap / render thread | GL main / entities lap | Vulkan GPU entities | GL GPU entities |
|---|---|---|---|---|
| `occl_open` (mob crowd, visible) | 1.55 / **1.27** / 1.43 | 2.08 / 1.38 | 36 µs | 2 685-2 823 µs |
| `n1_mobs` | 1.28 / **0.93** / 0.95 | 2.24 / 1.24 | 48 µs | 542 µs |
| `occl_caves` (mobs hidden) | 1.16 / **0.77** / 0.56 | 1.78 / 0.95 | 0 | 65 µs |
| `ents_items` | 0.45 / 0.16 / 0.42 | 0.99 / 0.32 | 18 µs | 13 µs |
| `part_storm` | 0.40 / particles 0.08 / 0.25 | 0.85 / 0.16 | 3 µs | 6 µs |

Option A/B in `occl_open` (main / render thread ms): all on 1.58 / 1.44; `vk_native_model_walk` off 1.96 / 1.82;
`entity_graph_cull` off 1.71 / 1.55; `entity_indirect` off 1.74 / 1.63; `emu_thread` off 2.85 / -. Each landed option pays.
**The visible model walk (`l_entities` 0.93-1.27 ms) is the largest CPU item in mob scenes; hidden mobs still cost 0.77 ms**
(SOD-17 runs their model code against the dry sink for the shared pose state). Particles and items are small.

### 2.3 GPU at 3840 x 2160, Vulkan (µs; the weak-iGPU stand-in, SODIUM_GAPS 2)

| scene | frame | opaque terrain + late sky | clouds | translucent | weather | entities | hand lap |
|---|---|---|---|---|---|---|---|
| forest | 505 | 307 | 130 | 18 | 0 | 0 | 2 |
| sg_village | 623 | 350 | 159 | 57 | 0 | 0 | 8 |
| rain | 1 469 | 389 | 143 | 20 | **863** | 0 | 0 |
| n1_mobs | 316 | 106 | 50 | 0 | 0 | 115 | 5 |
| view_water | 545 | 134 | 22 | 130 | 0 | 0 | 196 |
| occl_caves | 214 | 152 | 17 | 0 | 0 | 0 | 5 |

The forest frame was 1.67 ms of GPU on 2026-10-23 (SOD-15, SOD-22, SOD-5 since). The GPU is no longer the limit on this PC
in any scene but `rain`, whose fancy weather fill (59 % of the frame) has no exact shortcut (the radius is a look option,
dropped). Clouds are 21-26 % of light 4K frames (two blended passes of fill); `view_water`'s 196 µs hand-lap segment is
unexplained. Neither is ranked: no exact form with a measured gain is known yet.

## 3. Server: where the tick goes now (aws, 1 round, inclusive % of the tick thread)

| phase | ticks | entities | mean / p95 ms |
|---|---|---|---|
| fly | 401 | 344 | 8.4 / 26.1 |
| crowd (8) | 401 | 1 766 | 18.7 / 41.2 |
| busy | 1 200 | 2 460 | 20.6 / 32.0 |
| tnt | 300 | 3 504 | 24.8 / 42.3 |

- **busy**: AI 21.5 (`goal_selector_tick` 17.2; `find_path` 15.3 = `valid_node` 9.9, `blocking_type` 6.7 of which
  `blocking_type_raw` 4.9 self and `BlockMemo::slot` 3.4 self) | `tick_server` 19.8 (self 6.0, `tick_block` 3.5, ticking-set
  rebuild 5.0: `JavaHashMap<_, ChunkPos>::insert` 2.0 + 1.5 and `TreeBin::find_from` 1.5) | `entity_map_tick` 12.0
  (`SyncedData::update` 3.4, self 3.3, `current_into` 2.5) | `entities_in_box_of` **7.1 (6.8 self)**: callers
  `target_goal_can_start` 2.8, `get_collisions_as` 2.6, `push_away_colliding` 1.4 | `get_collisions_for` 5.8 (block list 3.0)
  | `entity_working_copy` 7.4 | `apply_liquid_drag` **4.7 (4.6 self)** under `check_water_collisions` | `ChunkLookup::fill`
  **3.5** + `area_loaded` **3.5** | `Section::get_block` 4.4 self | unattributed `libc` self 9.0 (memcpy / malloc).
- **tnt**: the same order; `entities_in_box_of` 6.7 self, `blocking_type_raw` 5.6, `apply_liquid_drag` 3.7,
  `fill` 3.4, `explode_full_body` 3.1.
- **fly** (exploring): `populate_chunk` 41.7 (`place_veins` 22.6 of which `VeinFeature::place` **15.8 self**, its
  `set_block_with_metadata` 6.6; `LiquidFallFeature` 7.4) | `unload_chunk_now` 17.6 (`Chunk::write_nbt` **8.8**:
  `JavaHashMap<Nbt>::insert` 5.6, `JString::from` 5.2; region write 5.7 runs inline in the probe, on the IO thread in the
  server) | `tick_block` 13.6 (fresh liquids 10.1) | `update_light` 9.8.
- **crowd**: `load_chunk` 32.8 (populate 28.9), `tick_server` 23.2, entities 22.6, CFB8 6.0 (the probe's copy),
  `entity_map_tick` 5.2.
- Since 2026-10-21 (SERVER_PERF 0): SP11, SP12, SP15 (held heavy fields) and PATH-PERF landed, SP13 was measured small. Still
  open from that list and still visible: SP14, SP17, the liquid / box half of the old SP15, SP16, SP18, SP19, SP7.

## 4. Ranked items (expected gain / cost)

### PERF-1 (S-M, client, both renderers): per-layer draw lists without window scans
- **What.** `RenderWorld` keeps, per layer, the slots with `lists[pass] != 0` in `sorted` order (rebuilt in `sort_chunks` /
  `sort_by_distance`, patched when a slot's list appears or goes), and `cull_chunks` writes the visible flags into a dense
  per-slot bit array. `render_pass` walks the short list and reads the bit instead of the `&dyn Fn` + `HashMap` lookup.
- **Why exact.** The `SectionDraw` list handed to the sink is the same sequence (same slots, same order, same ghost flags):
  a `debug_assert` / `MC_*_CHECK` compares it with today's scan every frame. GL draws the same lists in the same order.
- **Gate.** List equality over a fly path at views 8 / 16 / 32 with the check on; `gltrace.py` GLTRACE OK; screens 0.000 %.
- **Gain.** Terrain span 0.24 -> ~0.08 ms and translucent 0.10 -> ~0.04 ms at view 16 (about -0.2 ms of a 0.77 ms main
  frame, -25 %); at view 32 / cave 0.45-0.54 + 0.29-0.31 -> ~0.2 (about -0.55 ms, -18 %). Based on 2.1 (span minus record).

### PERF-2 (S, client, both): the F3 render counts only when shown
- **What.** `count_render` (`chunk_counts` over every slot, plus a culling pass over every entity) runs only on frames whose
  debug screen shows "C:" / "E:" (or is folded into PERF-1's lists).
- **Why exact.** The counts feed the F3 strings only (the builder greps every reader of `render_counts` first; vanilla computes
  them as a side effect of drawing, which has no other reader). Frames with F3 open compute them exactly as today.
- **Gate.** Screens 0.000 % including the F3 scenes; a unit test that the counts equal today's when asked.
- **Gain.** `l_count` 0.10 ms at view 16 (-13 % of the steady frame), 0.18-0.20 ms at view 32 (-7 %).

### PERF-3 (S-M, client, both): block-entity list cached between frames
- **What.** One `Drawn` list per frame (not two), rebuilt only when a chunk loads / unloads or a chunk's `block_entities` or
  a block-entity block changes (a generation counter on the chunk map); the spawner display scan driven by the same counter;
  `View::entity` by index instead of a linear find.
- **Why exact.** The list is the same sequence as a fresh `fill`; the cache is a memo of a pure function of the chunk map
  (a `checked` build re-fills and compares every frame).
- **Gate.** The cached-vs-fresh compare over a play path with chest / spawner edits and chunk churn; screens 0.000 %
  (`chest_*`, `ents_*`); GLTRACE OK.
- **Gain.** `l_blockent` 0.075 -> ~0.02 ms at view 16; 0.39-0.47 -> ~0.05 ms at view 32 (-0.35..0.4 ms, -13..15 %). Based on 2.1
  and the frame log's growth with the loaded area.

### PERF-4 (S, server): chunk lookup that stops missing (SP14 as briefed, SERVER_PERF 0.7)
- **What / why exact.** A larger `ChunkLookup` slot window and a better area-memo hash; a cache of the chunk map
  (`debug_assert` against the map).
- **Gate.** The oracle suite unchanged (`remote.py test`), perfbench A/B (`remote.py perf --rev A --rev B --rounds 5 --phases busy tnt crowd`).
- **Gain.** `fill` 3.5 + `area_loaded` 3.5 % of busy, 3.4 + 0.9 % of tnt -> busy +3..4 %, tnt +2..3 %.

### PERF-5 (M, server): entity box queries that skip what cannot match (Lithium `entity.collisions`, SP17 widened)
- **What.** Per entity-section list, counts per class bit (living, player, item, and "has a collision box": boats and
  minecarts, whose `getBoundingBox` is non-null). `entities_in_box_of` skips a list with no entry of the asked mask, and
  `get_collisions_as` for a mover whose `getCollisionBox(other)` is always null skips the lists without collision-box entities.
- **Why exact.** Same entities in the same order: only lists that contribute nothing are skipped (the predicates are pure
  class tests and box tests; no draw, no side effect). Counts kept by the list add / remove paths, recounted in `checked`.
- **Gate.** Oracle suite + mob / vehicle tests unchanged; a randomized test of the query against a full scan; perfbench A/B.
- **Gain.** `entities_in_box_of` 6.8 % self busy / 6.7 tnt; the collision callers (2.6) mostly go, target selection (2.8)
  partly -> busy +4..5 %, tnt +4..5 %.

### PERF-6 (M, server): box scans skip empty and liquid-free sections (the open half of SP15, Lithium `block.fluid`)
- **What.** `Section` keeps `liquid_count` next to `non_air`; `handleMaterialAcceleration` (`apply_liquid_drag`),
  `contains_material` and `block_collisions_list` read their box section by section and skip a section with no liquid
  (resp. no non-air block).
- **Why exact.** A skipped cell would have answered "no liquid" / "no box" (air has no collision box and no material match),
  and the visiting order of the cells that contribute is unchanged. Every writer of `Section.blocks` keeps the counter
  (grep first; `checked` recounts at load / save).
- **Gate.** Oracle suite (liquid, collision, boat, mob movement tests) + perfbench A/B.
- **Gain.** `apply_liquid_drag` 4.6 % self busy / 3.7 tnt, part of `block_collisions_list` 3.0 and `Section::get_block` 4.4
  -> busy +3..5 %, tnt +3..4 %.

### PERF-7 (L, client, Vulkan): the rest of the visible entity models native (SOD-18 step 2)
- **What / why exact.** As SODIUM_GAPS 6 (SOD-18): the part tree walks the emulator's own `f32` matrix maths (N1b `mstack.rs`)
  and appends instances; GL only for real state changes. `MC_GFX_DIFF=vk_native_model_walk` byte-identical.
- **Gate.** `MC_GFX_DIFF` on `occl_open`, `n1_mobs`, `ents_*` with random cameras; the look gate.
- **Gain.** `l_entities` 1.27 / 0.93 ms main + 1.43 / 0.95 ms render thread (`occl_open` / `n1_mobs`). Step 1 already cut
  the main 1.96 -> 1.58 ms (2.2's A/B); a native walk for the remaining calls: estimate -0.5..0.8 ms main in mob crowds.

### PERF-8 (M, server): chunk NBT write without allocation churn (SP16 as briefed)
- **What / why exact.** Interned / static key `JString`s and a pre-sized `JavaHashMap` that reaches the same table capacity as
  the incremental growth (the saved key order depends on it). Region bytes identical.
- **Gate.** Region / save golden tests byte-identical; perfbench `fly` and `crowd` A/B.
- **Gain.** `write_nbt` 8.8 % of `fly` (`insert` 5.6, `JString::from` 5.2 inclusive) -> exploring +4..6 %.

### Next, not yet rows (measure first)
- **Hidden mobs without the dry model walk** (`occl_caves` 0.77 ms main for 6 draws): skip an entity's dry walk when every
  shared pose field it writes is written again before any read by the next drawn user of that model; proof per renderer,
  `MC_OCC_DIFF` gate. M-L, up to -0.6 ms in mob caves.
- **`VeinFeature::place`** 15.8 % self of `fly`: `perf annotate` first (SP8 showed the maths is not the cost); a section
  cursor for the `get_block` reads if it is the chunk resolve.
- **SP18** ticking-set rebuild (5.0 % busy) with the Opus design of SERVER_PERF 0.4; **cross-search path memo** per tick
  (`blocking_type_raw` 4.9 %, needs a block-change stamp); idle `updatechunks` 0.07 ms; Vulkan clouds fill at 4K.
