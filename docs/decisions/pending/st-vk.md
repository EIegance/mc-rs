# ST-VK: the World Studio on Vulkan (slice 13 of PRESETS-2)

User answer 2026-11-01 (PRESETS-2 section 9, question 4): Vulkan only, no GL fallback. The OpenGL viewer (`gl3d.rs`, eframe's glow backend) is gone.

Decisions made (nothing in the spec settled them):

1. **Host.** `eframe` is dropped. The window is our own winit loop (`world-studio/src/vkhost.rs`) with `egui-winit`; egui is painted by
   `render-vk/src/studio/ui.rs` (no `egui-ash-renderer`: its egui version never matches ours). The 3D views render into their own images and the UI shows
   them as textured quads, so panels and windows overlap a view correctly. A machine without Vulkan gets an error dialog and exits.
2. **Session file.** eframe's persistence is replaced by `%APPDATA%/mc-world-studio/state.txt` (`vkhost::Storage`, same keys as before). The window's
   position and size are no longer remembered (MC_STUDIO_SIZE and the default 1280 x 780 apply).
3. **TAA** stays a setting but is drawn as FXAA (the history buffer was not ported). MSAA is not used.
4. **Culling.** Opaque chunks are culled by a compute shader that appends indirect draws (`vkCmdDrawIndirectCount`); the see-through layer is sorted and drawn per
   chunk on the CPU side. `MC_STUDIO_CPU_CULL=1` draws the CPU-culled list per chunk (A/B switch).
5. **Far field** (`ViewLook::far`, View menu): 0 off, 1 / 2 / 3 = 0.5 / 1 / 2 km radius, up to three 128 x 128 clipmap levels (8, 16, 32 blocks per texel). **Default off**:
   its heights come from the 2D map engine (a full `build_terrain` per chunk, ~0.4 ms each) and take a few seconds of all cores at 2 km; ST-REGEN
   replaces that feed with the density-grid corners. The GPU side does not change then.
6. **Cave x-ray** (`ViewLook::xray`, "Volume x-ray" checkbox / View menu): the terrain is drawn as a ghost and a brick volume (classes cave air, water, lava, 8 ores)
   is ray-marched over it. The class of a cell is "under the column's highest opaque block"; ocean water above the sea floor is not a class. Default off.
7. **Entity turntable** (`model3d.rs`) was the second GL user: it is now a small software rasteriser into an egui texture (a mob is a few hundred triangles).
8. Nothing about packets, blocks or world formats changed, so `mc_update::COMPAT` is not bumped.

Env switches (measurement, not settings): `MC_STUDIO_GPU_TIME=1` (one line a second: ui / record / gpu ms per frame), `MC_STUDIO_VK_VALIDATION=1`,
`MC_STUDIO_UNCAPPED=1` (no vsync), `MC_STUDIO_CPU_CULL=1`.
