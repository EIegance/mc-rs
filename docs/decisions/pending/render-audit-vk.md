# RENDER-AUDIT: Vulkan sections that do not render (user 2026-10-30)

Reports: sections missing (holes in the surface with caves below), thin triangles missing at edited blocks, cut-off terrain; Vulkan only.
Cause not reproduced (no GPU run: bounded by the coordinator's note "uncommon"). Read-through findings and what was done:

1. **Cull table never flushed** (`terrain/renderer.rs`): the compute culling reads `cull_table` (host-written, `CpuToGpu`); only `table` was flushed.
   On a memory type without HOST_COHERENT the GPU read stale/zero entries = sections not drawn. Both tables are flushed every frame now.
2. **A failed transfer blanked the terrain** (`record_pass_in_frame` returned the error before any draw) and **one frame staged every pending
   upload** (a join / teleport burst can exceed a weak GPU's staging buffer, and every later frame then failed the same way, forever).
   Now: a failed transfer is logged, the uploads stay pending (not drawn), the frame draws what exists; at most 64 MiB are staged per frame
   (`UPLOAD_BUDGET`, the rest follows); the frame slot's descriptors are written even when the uploads fail (a grown table was replaced).
3. **Section graph culling (SOD-6) is on for Vulkan only** (`section_graph` on, `section_graph_gl` off): "GL is fine" fits a graph bug.
   Not found by reading. A runtime watchdog (`render_world::audit_graph`) tests two ghosts every third frame with 48 random segments each
   against the quads the walk was made from; a segment that reaches a ghost at a point inside the frustum switches the graph off for 10 s
   and logs section, eye, walk numbers (`graph-audit` in the flight recorder). A false positive costs only culling speed.
4. **Always-on terrain audit** (`terrain/audit.rs`): every id the game lists must map to a live slot with the layer and the same key; every 64th
   frame the whole book is scanned (ranges inside arena and buffer, table entry, cull entry rewritten if different); stuck uploads are
   reported after 90 frames. Lost sections are meshed again by the client (`render_world::poll_audit` -> `MeshQueue::mark_section`, each key at
   most once per 5 s, only while the game still holds the mesh). Flight recorder tags: `vk-audit` (events), `vk-frame` (once a second),
   `graph-audit`.

Decisions: budget 64 MiB; audit cadence (every 3rd frame, every 64th frame); graph off for 10 s after a catch; heal by remesh, not by a
GPU readback. Not covered: GPU-side corruption of an arena (needs the readback check `MC_VK_TERRAIN_CHECK=N`), a section the game never
meshed, and graph errors whose points lie outside the frustum or only at an edge.
