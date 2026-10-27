# WG-D6: the client over the world's bounds (decisions the spec left open)

- **One span, pushed down.** `Game::sync_span` (every tick and at start) reads the world's bounds (`min_section .. max_section`; a viewed scene: its chunks') and sets the renderer's slot grid,
  the mesh queue (`MAX_SY` 40 sections a column, masks u64), the region culler, the section graph's job rows and the sink. Vanilla bounds keep every index formula (rows 16, origin 0),
  the vanilla wrap of `mark_box` (`y % 16`) and the 16-frame cull stagger: 22 images (11 scenes, GL and Vulkan) are byte-identical to the build before.
- **No sparse slots.** The window holds a slot per (column, section) of the whole range (40 rows in a -128..512 world: 11 560 slots at render distance 8, one `Slot` each). Measured below;
  a sparse grid was not worth its code at this cost.
- **Vulkan terrain**: books and arenas already ignore y (a region is 8 x 8 columns). The frustum tree got one 16-section block per `section >> 4` (`octree::tree_key`), the region boxes
  and distances read `book::world_y` (a process-wide pair set through `TerrainSink::set_section_range`, vanilla 0..256).
- **Light.** Meshing reads the server's stored light of band sections; a missing section *below* the core band is dark (vanilla's "missing section = open sky 15" would light the
  deep band's unsent sections), a missing one above stays open sky. A band block change on the client runs `World::check_light` (the band engine) so a torch in the deep band lights
  its cave; `apply_bands` marks the deep band as made for that. The **client relight overlay (`client_relight`, off by default) covers the core band only**: it builds nothing for a chunk with bands.
- **Fog.** The clear colour's void darkening and the render-distance fog's void clamp count from the world's bottom (`y - min_y`): the deep band darkens towards its floor instead of
  being black and 5 blocks deep from y -4 on. The horizon (63) stays. Vanilla bounds: `y - 0`, bit-identical.
- **Clouds**: option `cloud_height` (128..512, default 128 = vanilla, Live), the key lives in `clouds_far.rs`'s list; its row is on the *Details* page because Fog, Sky & Clouds is full (12 buttons).
- **Weather / particles / F3**: the client's precipitation height walks down from the high band's top to `min_y`; particles use the world's accessors (no change); F3 gets one extra line
  `band: deep|core|high band (world y a to b)` only in a world with bands.
- **Perf layer**: `mesh_ahead` copies band sections too (found by a test: `compile_chunk_window` took the rows from an empty map). `ChunkMapView::span` is the centre chunk's bounds.
- **Not done**: the *integrated* (single-player) server opens vanilla-bounds worlds only (`worldgen: None` in `integrated.rs`), so a tall world is played through `mc_serve`; creating a tall
  world from the Create World screen is a later slice. Beds / signs / entity renderers above 255 were not looked at beyond what the world accessors give.

Measured (this PC, same saved world, vanilla terrain, render distance 8, one run each, medians of the steady frames): vanilla bounds vs -128..512 bounds, GL cpu_total median
0.440 -> 0.435 ms, GPU (GL_TIME_ELAPSED) 0.504 -> 0.506 ms; Vulkan cpu_total 0.262 -> 0.282 ms (cull +8 us, terrain +10 us per frame).
