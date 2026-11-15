# Resident pass lists for the opaque terrain pass (2026-11-14, builder, no user decision: same picture, no setting)

- What: the opaque colour pass (layer 0) of the native Vulkan terrain is no longer made on the game thread as a list of `SectionDraw`s. The game keeps
  bitmaps over the window's slots (`SlotLog` in `render_world.rs`: slots with a layer-0 list, slots whose geometry spills) and AND-s them with the
  visible bitmap (`prepare_visibility`) and the section graph's touched bitmap (`Done::touched_bits`, packed on the walk's worker); the sink gets one
  bitmap (`TerrainSink::draw_pass_bits`, ~8 KB at RD 32) and keeps the window's slot table itself (`set_slot_lists`: reset + changes of `refresh_slot_to`,
  the one place `Slot::lists` is written). The render thread (`Terrain::draw_pass_bits_in_frame`) turns the set bits into the same id list the
  list path hands over (`ids_of_bits`) and goes on through `draw_pass_ids_in_frame` unchanged (audit sample, cull, occlusion, solid split).
- Same set as the list loop (visible AND layer list AND `graph_drawn`), no ghosts (the pass is used only when `wants_ghosts` is false, i.e. the GPU
  culling serves the pass). Order is the slots', not the distance order: the GPU commands are made in counter order and the picture does not depend on it.
- Falls back to the list loop when: the sink is not the native one, a full detail ring or fog culling applies (they read the slot's origin), the visible
  bitmap is not current, `MC_LIST_CHECK`, `draw_lists` off, CPU draw path (ghosts wanted), depth-only pass, translucent layer (its order is the sorted one).
  Kill switch `MC_CP3_OFF=slotlists`.
- Not built: the cull compute reading the bitmap itself (a bit test per table entry instead of the render thread's expansion). The expansion on the render
  thread is ~one pass over the set bits; the game-thread loop was the cost (see the report's numbers), and the shader change would touch the occlusion
  stages (their lists come from the host list).
- The `chunk_audit` Light sample of listed ids still runs (the render thread has the ids from the bitmap).
- Measured (PC, RTX 4060 Ti, stress.py --client, interleaved A/B x3, 1080p): flyover32 main 0.67 -> 0.57 ms (-15 %), native80 0.67 -> 0.56, lod256 0.44 -> 0.40;
  render-thread work 0.44 -> 0.44 / 0.45 -> 0.45 / 0.35 -> 0.35, GPU 1.05 -> 1.05 / 1.06 -> 1.05 / 1.27 -> 1.28 ms (same). The water pass keeps the list loop.
- Picture gate `MC_GFX_DIFF=slot_lists` (`front_to_back_diff.py --key slot_lists`, 600 cameras, sg_cave / sg_mountain / sg_village): 600/600, 600/600, 595/600 identical;
  the 5 village cameras differ by 1-3 pixels, the same coplanar-tie noise the no-op key shows (3 of 600).
- The GPU integration test (`native_frame.rs`, bitmap passes vs id passes) is skipped on the VMs (no Vulkan device); it compiles under clippy.
