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
