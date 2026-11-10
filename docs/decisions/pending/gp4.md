# GP-4 (T-1 table culling, T-3 fast frustum flags) - decisions (builder, 2026-11-08)

Branch worktree-agent-acc9d9681ac60229b. Plan: `docs/extensions/perf/GPU-PLAN.md` GP-4.

## T-1 `vk_table_cull` (Video > Performance > Culling, Live, default ON if the diff gate is clean; see Result)
- **Deviation from the plan's wording, on purpose.** The plan says the GPU culls the opaque pass from the resident table by the frustum alone and relies on
  "vanilla's list is a superset". The game's list is more than the frustum flags: SOD-6 graph ghosts, LOWEND-FOG culls, the LOD ring's columns, the
  pending uploads. Dropping those would draw more (the graph and fog cull exist to save GPU time) and, for the ring, double-draw. So the game still decides
  the set: it hands the sink the ids of the sections to draw as a **bitmap over the client ids** (ghosts left out) instead of a list of draws; the render
  thread turns it into a bitmap over the table slots (one pass over the set bits; layer / pending checks and the RENDER-AUDIT as before) and the compute
  passes (`terrain_cull.wgsl`, the occlusion split `terrain_occlude.wgsl`) run one invocation per table slot and test the bit. No list is made or copied
  per pass; the solid and cut-out opaque passes share the bitmap. **The set of sections is exactly the list's**, so the picture needs no accepted ties
  (command sets are equal; only the atomic order inside a region differs, as it does between two runs of the list path).
- Vanilla's cull flags stay on the CPU. The translucent passes and the depth-only pass keep the game's list (ordered compaction, vanilla's stale
  `sortedChunks` order); the plan's "upload it only when re-sorted" for the translucent list is **not done** (its list is the game's per frame and a
  resident copy needs the sort order's change log; left for later, small gain).
- A bitmap pass that cannot be culled on the GPU (the GPU culling switched off or failed between the game's decision and the render) is turned back into a
  list in slot order (`Inner::unmask_pass`), so a switch never blanks a frame.
- The game thread reads an atomic flag (`Terrain::table_cull_active`) for each opaque pass, never the terrain's lock (the render thread holds it while recording).
- Off = today's path byte for byte (no bitmap is built, `PassDraw::id_mask` is None, the shaders' uniform flag is 0).

## T-3 SIMD frustum flags
- `Frustum::contains` (vanilla's `FrustumData.contains`, used by `cullChunks`' per-section test and the entity culling) takes one sum per plane at the corner that
  can be in front (the sign of each plane coefficient picks min or max of each axis) with two planes per SSE2 register. IEEE `*` and `+` are monotone, the
  operations stay in the original's order and nothing is fused, so the answer is the eight-corner loop's exactly (unit test: 200 000 random boxes on 400 random
  cameras, equal answers; odd numbers (NaN, infinite, inverted boxes, NaN planes) go to the scalar loop). No setting: lossless, always on.
  `Frustum::contains_scalar` stays as the reference.

## Result (2026-11-08, RTX 4060 Ti, gen_bench.py plains / mountain, cross-built client)
- **Picture gate.** `table_cull_diff.py` (screens, byte compare, list vs table, occlusion off and forced on, RD 16 and 32): all identical on sg_cave, sg_mountain,
  sg_village, forest, mv_water0, leaves_spruce, occl_caves; plains + occlusion `always` showed 1 px at RD 16, which list-vs-list also shows (noise floor).
  `MC_GFX_DIFF=vk_table_cull` (solid_split_diff.py --key vk_table_cull, 400 random cameras a scene, 11 scene-runs): 28 cameras differ, **each by exactly 1 pixel**
  (a coplanar tie whose draw order changed: the table path orders a region's commands by slot, the list path by the game's nearest-first list; the plan
  accepts this, as for `vk_gpu_occlusion`). The `particle_culling` no-op baseline: 0 of 800.
- **Numbers** (ms per frame, medians; rt = render thread CPU). Clean alternated A/B at plains RD 32 (4 runs each, table off -> on): `terrain` span (main)
  0.162 -> 0.139, rt CPU 0.742 -> 0.696, terrain record 0.227 -> 0.209, main `cpu_total` 0.862 -> 0.847, GPU frame 0.639 -> 0.653 (terrain pass 0.367 -> 0.372, noise).
  Two-round table, off -> on, mountain: RD 12 `terrain` .036 -> .030, rt .301 -> .295; RD 16 .053 -> .045, .355 -> .328; RD 24 .100 -> .085, .528 -> .482;
  RD 32 .165 -> .144, .772 -> .696. So the gain is **0.01-0.03 ms main and 0.01-0.1 ms render thread, growing with render distance**; GPU unchanged within
  noise on the RTX. That is the low end of the plan's -0.1..0.25: the game's per-section loop (flags, graph, fog) stays. A laptop CPU 2-3x slower per core:
  about 0.1-0.2 ms of the frame at RD 32. The GPU side (one invocation per table slot, a bit read for most) is not measured on an iGPU.
- **T-3**: `cull` span, T-3 build vs base, table off: no measurable change (mountain RD 32 0.193 vs 0.233 in a noisy base run, plains RD 32 0.197 vs 0.189).
  Region classification already decides most sections, so few per-section tests remain. Kept: exact, free, and the entity culling uses `contains` too.
- **Default ON** (`VK_TABLE_CULL_DEFAULT`): the picture gate is clean, off = today's path, the gain is small but positive and grows with distance.
- The row is on the Vulkan page (Performance > Culling): Optimisations and Vulkan Optimisations are at the twelve-control limit.

## Removed (TABLE-CULL-REMOVE, 2026-11-09)
T-1 (`vk_table_cull`, the bitmap culling of the opaque pass) is removed: it showed the wall-through flash when a door opened and saved only ~0.02 ms on the RTX. T-3 (the SIMD frustum test) stays. The settings file keeps an old `vk_table_cull=` line as an unknown key.
