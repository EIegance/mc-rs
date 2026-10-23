## D-pending: Exact visibility-graph culling of terrain sections (SOD-6)

**What.** `crates/client/src/section_graph.rs` (not vanilla, invisible): per meshed section, components of its 4096 cells joined by crossings open
both ways, one-way edges between them, per face the 256-bit cell masks; per frame a walk from the cells the eye's near-plane box touches,
outwards only per axis, cell-exact at section faces, gated by the frustum (box + 2). Untouched sections stay in the pass as *ghosts*
(`SectionDraw::ghost`, `render_vk::terrain::GHOST`). Keys `section_graph` (Vulkan) / `section_graph_gl` (GL), both **default off**, live, in-game rows
(Renderer / Performance) and launcher checkboxes. Gate: `tools/scripts/graph_diff.py` (`MC_GFX_DIFF=section_graph`), scenes `sg_cave`, `sg_mountain`,
`sg_village` (new oracle captures; GL 0.000 % for cave and mountain; village masks one box of an existing gap: a cave mouth lit in the port, dark in vanilla).

**Rules found by the differential test (not in the plan).**
1. *No block table.* A crossing into cell b is blocked only by b's drawn whole-cell opaque quad facing the mover (C1's `FaceMasks`); everything else
   is open, so unmeshed sections, culled stone faces and an eye inside a block are handled by the same rule.
2. *Seam cracks.* Each section has its own f32 matrix (`T(region-cam) T(origin&1023) T(-8) S(1.000001) T(8)`): quads of neighbouring sections do not
   meet exactly and a pixel now and then shows what lies behind (a cave floor through the ground). So a quad with an edge on its section's box never
   blocks. Without this rule: 3 of 40 cave cameras, 1 of 40 mountain cameras differed by 1 px; with it 0. Cost: culling 79 -> 68 % (cave).
3. *Draw order.* The GL sink draws per 1024 render origin, VK10's opaque pass per region, each in first-seen order; coplanar overlap at seams ties in
   depth and the later group wins. Dropping a section changed the group order (1 px, `occl_caves` camera 1104). Ghosts keep their group's place.
4. *Eye.* The projection centre is the inverse model-view's origin (vanilla's -0.1 z step), radius = near rectangle's corner distance x the
   inverse model-view's stretch.

**Evidence.** Unit: brute-force rays vs the walk (40 random cave worlds x 6 eyes, missing quads, undrawn sections, eyes in rock; with and
without the seam rule), rooms, components, spill, near radius. `MC_GFX_DIFF=section_graph`, 2000 cameras per scene, 5 scenes (`occl_caves`,
`sg_cave`, `sg_mountain`, `sg_village`, `explore`): GL 10 000 identical; Vulkan CPU lists (`gpu_culling=off`) 2 x 10 000 identical (seeds 7, 11,
radius 12 and 32); 62-68 % of section draws left out. Vulkan with VK11 GPU culling: 1-45 cameras per 2000 differ by 1 px, the same class as a
no-op toggle (`particle_culling` on these scenes: 0-29 per 2000): VK11's unordered atomic append flips coplanar ties by itself.

**SOD-6b: watertight seams (Vulkan only, NOT vanilla).** The seam rule above made the exact graph useless (0-3 % culled in the live bench world). New key
`vk_watertight_seams` (default **on**; Vulkan native terrain; in-game row "Watertight Seams" and a launcher checkbox, live): the terrain shader
(`terrain.wgsl`, mode flag 2) places a vertex as `((origin - cam_floor) + local) - cam_frac`, then the combined `mvp`: the integer sum is exact in f32, so a corner
shared by two sections is bit-identical whichever section draws it and the rasteriser leaves no crack; the original's per-section matrix chain and its
1.000001 scale are left out. Off = the original's chain (byte-identical to the previous build). With it on (and `terrain_path=native`) the graph uses the
quads on a section's box too (`section_graph::set_seams_block`; the sections' components are made again from their `FaceMasks` when the switch changes,
`WorldRenderer::remake_graph_for_seams`). `section_graph` now defaults on for Vulkan; `section_graph_gl` stays off and GL keeps the exact rule.
Look change (Vulkan only): no 1.000001 scale and exact placement move a few edge pixels: 258-1181 px of 854x480 (0.06-0.29 %) differ from the previous Vulkan
picture; against the vanilla golden 0.07-0.36 % (the previous Vulkan: 0.06-0.27 %).

**Evidence (SOD-6b).**
1. `MC_GFX_DIFF=section_graph`, graph off vs on, Vulkan CPU lists, 2000 cameras x 5 scenes (`occl_caves`, `sg_cave`, `sg_mountain`, `sg_village`, `explore`), seed 7:
   watertight on **10 000 / 10 000 identical**, 59-80 % of the section draws left out (watertight off: 56-58 %, also 10 000 identical); seed 11 radius 32: 10 000 identical.
   With VK11 GPU culling on (default), 3 scenes x 2000: identical.
2. Watertight off vs the previous build (`a0a3c59b`, built separately), 7 scenes (screens): byte-identical, with the graph off and on; watertight on + graph = watertight on, byte-identical.
3. Cracks: the same blocking rule under the original's matrices (`MC_SECTION_GRAPH_SEAMS=block`, watertight off): 84 / 42 / 44 / 21 of 2000 cameras differ (`sg_cave` / `sg_mountain` / `sg_village` / `explore`; 0 in `occl_caves`);
   watertight on: 0 of 10 000. Unit: a corner shared by two sections is the same bits (`pass.rs`).
4. Default GL, `screens.py all` over 9 scenes (forest, explore, occl_caves, sg_*, blocks1a, ents_far, gui_hud_1280): 0.000 %.

**Bench** (PC RTX 4060 Ti, 1280x720, Vulkan, perf bench world seed 4242, `graph_bench.py`, 2 interleaved rounds, medians; the PC was shared with another agent's bench, so
frame times carry about +-5 % noise). `off` = no graph, original matrices; `exact` = graph, original matrices; `block` = graph + watertight (the new default); `wt` = watertight, no graph.
Drawn = terrain sections the opaque pass drew, GPU = terrain-pass GPU ms (`MC_GPU_TIMER`), frame = wall ms per frame, walk = main-thread graph ms.

| place | view | off frame / gpu / drawn | exact frame / gpu / drawn | block frame / gpu / drawn / walk | wt frame / gpu |
|---|---|---|---|---|---|
| cave | 16 | 1.879 / 0.442 / 1852 | 1.842 / 0.420 / 1845 | 1.936 / 0.076 / 90 / 0.005 | 1.842 / 0.426 |
| cave | 24 | 2.884 / 0.430 / 1866 | 2.881 / 0.431 / 1860 | 2.806 / 0.081 / 105 / 0.008 | 2.751 / 0.469 |
| cave | 32 | 4.958 / 0.430 / 1777 | 4.928 / 0.422 / 1731 | 5.259 / 0.097 / 161 / 0.025 | 4.923 / 0.448 |
| mountain | 16 | 1.731 / 0.562 / 1851 | 1.851 / 0.496 / 1851 | 1.807 / 0.463 / 1011 / 0.007 | 1.729 / 0.500 |
| mountain | 24 | 2.204 / 0.597 / 2371 | 2.257 / 0.589 / 2330 | 2.271 / 0.505 / 1494 / 0.011 | 2.208 / 0.592 |
| mountain | 32 | 3.076 / 0.524 / 2098 | 3.472 / 0.507 / 1941 | 2.962 / 0.454 / 1507 / 0.014 | 3.061 / 0.538 |
| surface | 16 | 0.999 / 0.475 / 1668 | 1.034 / 0.470 / 1668 | 1.010 / 0.400 / 872 / 0.004 | 1.199 / 0.948 (one noisy pair) |
| surface | 24 | 2.192 / 0.506 / 1867 | 2.193 / 0.508 / 1871 | 2.232 / 0.445 / 1152 / 0.011 | 2.161 / 0.511 |
| surface | 32 | 3.172 / 0.448 / 1547 | 3.154 / 0.569 / 1585 | 3.095 / 0.425 / 1191 / 0.017 | 3.071 / 0.461 |

Reading: the exact graph culls nothing (drawn equal to off). With watertight seams the graph leaves out 95 % of the sections in a cave (GPU 0.43 -> 0.08 ms), 20-45 % on
mountain and surface (GPU -10 to -20 %), and the walk costs the main thread 0.004-0.025 ms (it runs on a worker). The frame is CPU-bound on this card (GPU 0.4-0.6 ms of 1-5 ms), so the
frame time does not move beyond noise; the gain is GPU headroom (high resolutions, weak cards) and it does not cost CPU. Watertight alone (`wt`) costs nothing (its shader is simpler than the chain).

**Why default on (Vulkan).** Proven pixel-identical, free on the main thread, big GPU saving where the card is the limit; GL stays exact and off. The only visible change is
the watertight look (above), which is its own option.

**Alternatives.** Sodium's 6x6 face graph from a block table (unsound for unmeshed neighbours and seams); a frustum-free walk cached per eye
cell (visits the whole window, 4 ms at view 16); filtering instead of ghosts (changes draw order).

**Open.** The build on the meshing workers; VK11's ordered compaction (deterministic GPU order); SOD-9 (entities by the graph). C1 (entity occlusion) has the same seam-crack exposure
under the original's matrices (rare 1 px differences possible); with watertight on it could use the box quads too. The edit of `vk_watertight_seams` reaches the terrain at the
next frame's `apply_options` while the graph's rule switches at once (one frame in which the rule and the vertices disagree).
