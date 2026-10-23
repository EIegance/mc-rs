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

**Bench** (PC RTX 4060 Ti, 1280x720, perf bench world, interleaved, medians): BENCH_TABLE

**Why default off.** The frame is CPU-bound everywhere measured (GPU 0.3-0.5 ms of a 1.4-3 ms frame); the graph halves terrain GPU time but the
walk (0.4 ms at view 16 in a cave) and the per-section build run on the main thread.

**Alternatives.** Sodium's 6x6 face graph from a block table (unsound for unmeshed neighbours and seams); a frustum-free walk cached per eye
cell (visits the whole window, 4 ms at view 16); filtering instead of ghosts (changes draw order).

**Open.** An async walk on a worker (eye box + widened frustum, plan's C5s) to make it free on the main thread; the build on the meshing workers;
VK11's ordered compaction (deterministic GPU order); SOD-9 (entities by the graph). C1 has the same seam-crack exposure (it trusts quads at
section seams): rare 1 px differences possible.
