# gpu-cost-3: resolution-independent terrain geometry (2026-11-20) - measured, nothing landed

Question: can the ~0.5 ms (RD32) of geometry-bound terrain be cut without changing the picture? Answer: not by any change to the vertex format, the vertex shader,
the draw / indirect call count or the culling compute; the cost is the number of triangles the GPU sets up. No code landed (ablation branch `gpu-cost-3-abl`, not for landing).

Ablations (one exe, env switch in the pass uniform / cull shader, forest, 2560x1440, default settings, GPU ms of the GP-0 terrain pass, `MC_GC3_ABL` / `MC_GC3_NODRAW`):
- No draw at all (cull + occlusion compute and box passes still run): terrain 0.00 at RD12 / RD32 (forest and village). The culling compute is free.
- All vertices clipped away (VS runs, nothing rasterised), occlusion off or on: RD12 0.01, RD16 0.07, RD24 0.28, RD32 0.64-0.65 (forest); village RD32 0.40 (base 0.36). Base RD32 terrain 0.69.
- Trivial vertex shader (no vertex / palette / table fetch, no matrix, constant output) on top of that: RD24 0.28 -> 0.27, RD32 0.64 -> 0.64. Vertex fetch, palette decode and the matrix are free.
- Same draw commands (same count, same sections) but one quad (or at most 8) per command: RD24 0.29 -> 0.01, RD32 0.64 -> 0.02. The per-draw cost is nil; the cost is per triangle.
So at RD32 the geometry cost is primitive throughput (index -> assembly -> clip) of every in-frustum section's quads, hidden or not; it rises faster than the section count
because the far rings hold more quads per section on screen. Occlusion culling (section granularity) already removes about a third of it.

What is left would change the data, not the shader: spatial clusters of quads inside a section with their own frustum / back-face / Hi-Z tests (Nanite-style). The opaque layer is
sorted by facing today; clustering reorders quads inside a facing and so the tie-break of coplanar equal-depth quads: not guaranteed 0 px, and a multi-day slice. u16 indices or
smaller vertices would save bytes that are not the limit. Fragment side: see gpu-cost-2.
