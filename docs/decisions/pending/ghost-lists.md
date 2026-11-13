# CLIENT-PERF-5: pass lists without ghosts for the native terrain's GPU paths

Decision (2026-11-12, builder, no user decision needed: same picture, no setting).

- SOD-6 "ghosts" (sections the graph / fog left out) stay in the pass list so the CPU path can place its region groups in the game's order.
  Both GPU paths (`gpu_pass`: opaque + depth-only, `ordered_pass`: translucent) skip ghosts, and their region order does not come from the list.
  So `TerrainSink::wants_ghosts(layer, depth_only)` (default true; the GL sink and test sinks keep ghosts) lets the Vulkan sink say "not needed":
  `Terrain::ghosts_needed` reads a lock-free `AtomicU8` that `Inner::publish_ghost_mask` keeps current (draw options, `gpu_failed`, device
  `drawIndirectCount`). `render_pass` then does not build / sort / hand over ~94 % of a far list. The pass' return value, the audit and fog-cull
  counters, `#terrain_drawn` and the stained-glass test (`leave_out`: a glass section that is a ghost still counts) are unchanged.
- Risk accepted: if a GPU pass fails (`gpu_failed`), the mask turns off from the next frame; the one frame whose list was built without ghosts is
  drawn by the CPU path without their group placement (only a coplanar-tie order of regions; the path is already a degraded fallback).
- Measured (RTX 4060 Ti, bench world, 3 interleaved rounds, other agents on the GPU): main CPU -0.015 to -0.02 ms at RD 16-32; fps / wall unchanged
  because this rig is GPU-bound once the LOD draws. Small: it helps where the main thread bounds the frame (weak CPUs, high RD).
- Not built: the remaining `chunk_audit=off` render-thread difference (audit_frame / lock): no measurement says it is contained.
