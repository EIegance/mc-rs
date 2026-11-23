# LOD-GPU-COST: lossless GPU savings in the LOD path (branch lod-gpu-cost)

Goal: the LOD pass grew 0.59 -> 0.71 ms (RD 32, 1080p) with lod-pt0718-b and V2-4; find savings that leave the picture pixel-identical. Rig: `tools/scripts/lodgpu_survey.py`
(gpucost_survey with a mountains scene, the frame log's LOD quad counters, `;`-lists in a side's `env.MC_CP3_OFF`), `tools/scripts/lodgpu_gate.py` (A / A2 / B pictures of a still camera).

## Where the LOD pass goes (RTX 4060 Ti, forest, RD 32, 1080p, medians of 3 interleaved rounds)
- 11.8 M quads resident; the GPU selection draws **1.0 M** (1.7 M before the face culling): the pass is not a function of the resident count.
- Sub-pass stamps (a temporary diagnostic, not landed): first-phase draws 0.82 ms, box raster + phase-2 compute + the scope break **0.078 ms** (the single-thread `cs_scan` was most of it), second-phase draws 0.003, water layer 0.014.
- Fragment work is small: with the fragment stage replaced by a constant (`MC_LOD_DEBUG`-style diagnostic, not landed) the pass is 0.75 ms of 0.92 (FS 18 %). At 4K (4x the pixels) the pass is 1.125 ms: it is vertex / raster bound, ~0.8 ns per drawn quad, linear in the drawn quads (no HiZ: 1.35 M quads, 1.09 ms).

## Landed: parallel bin scan (`MC_CP3_OFF=lodscan` = as before)
`cs_scan` ran one thread over 64 bins x the arenas (one dependent atomic load after the other) twice a frame, the second time between the halves of the opaque pass where the GPU waits for it.
`cs_scan_par`: one 64-thread workgroup an arena (Hillis-Steele scan in workgroup memory), same offsets and totals. Box phase 0.078 -> 0.038 ms, LOD pass 0.92 -> 0.885 ms (-4 %); numbers per scene in the report.

## Tried, measured, NOT landed (branch `lod-gpu-cost-full` keeps the code)
- **Indexed draw** (`vkCmdDrawIndexedIndirectCount`, 4 vertices a quad instead of 6, 20-byte commands): +5 % slower (0.950 vs 0.905 ms): an instance of a few vertices is a warp slot either way, the index fetch is extra.
- **Select-based corner / axes in the vertex stage** (no dynamically indexed local arrays; bit-exact, unit-tested against `mc_lod::mesh::quad_corners`): +-1 %, noise.
- **Pulled quads** (storage buffer per arena, plain draws of 6 vertices a quad, the section in the instance index; warps full of many quads' vertices): no change in the same clock state (first phase 0.823 vs 0.818 ms).
- **Fragment stage without local arrays / repeated foliage tint fetch**: no change (0.829 vs 0.821 ms).
The GPU clock moves 5 % between rounds on this PC (terrain pass 0.57 vs 0.60 ms): compare only sides of the same round.

## Verdict / where the real lever is
Per-draw cost is ~0.8 ns per drawn quad (vertex + setup + raster of 2 triangles), not the fragment work, not the draw call count, not the vertex-stage tables. The remaining lossless lever is
**fewer drawn quads**: a per-quad occlusion pass (HiZ pyramid of the depth the real terrain and the first phase left, a compute pass that compacts the visible quads of the sections the cull passed)
would cut the drawn quads that no pixel keeps (their share is not measured); real chunks cover the nearest 512 blocks, so their depth is in the buffer when the LOD pass starts. Not built (a day of work, own picture gate).
Also open: quads of the sections that straddle the real-chunk cover are drawn and discarded per fragment (cheap per-quad VS cull; est. <= 5 %).
