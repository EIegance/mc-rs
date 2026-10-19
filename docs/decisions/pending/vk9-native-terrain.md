## D-pending: native Vulkan terrain v1 (VK9)

**What.** `render_vk::terrain` (`crates/render-vk/src/terrain/**`, shader `shaders/terrain.wgsl`) draws the world's sections without the GL path, through the
client's `VkTerrainSink` (`crates/client/src/vk_terrain.rs`, the `TerrainSink` of VK8). Design D4, v1 = per-section draws:
- **Regions** 8 x 8 columns x 16 sections (`book.rs`), one device-local arena per layer (`renderer.rs`), sub-allocated best-fit with merging (`alloc.rs`). An arena that is full
  grows by at least half (a GPU copy; offsets keep their meaning). Frees (ranges, table slots, buffers, atlas images) are **deferred by the frames in flight**: a free made when
  `c` frames were submitted is released at the begin of frame `c - 1 + F`.
- **Compact vertex** 16 bytes (`vertex.rs`): x y z `i16` in 1/1024 block (section-relative; the mesher already is), block / sky light `u8` x 2, u v `u16` in 1/65536 of the atlas,
  rgba `u8` x 4. Converted from the `TessBuffer` on the meshing worker (`MeshEnv.preparer` -> `CompiledChunk.prepared`, performance layer), else on the main thread in `upload_section`.
  Quads keep the mesher's order; each quad's facing is classified and the layer keeps the mask (`facing_mask`, in the table; VK10 buckets by it). Anything but `GL_QUADS` panics "not ported".
- **Section table**: one 32-byte entry per section (origin, lod, `first_drawn`, facing mask) in a host-visible storage buffer; a draw is `vkCmdDrawIndexed(first_instance = slot)`
  over one shared quad index buffer; the vertex shader reads the origin, so there is no per-section matrix. Staging: one buffer per frame slot, one batch per frame.
- **Look**: reverse-Z D32 (`pass.rs` maps the GL clip z by `(w - z) / 2`, y flipped by a negative viewport height), atlas nearest / repeat, lightmap `(coord + 8) / 256` linear / clamp,
  alpha test `> 0.1`, fixed-function fog (linear / exp / exp2, planar or radial), `1.000001` section scale kept. Passes keep the game's order: layer 0 (cull back), layer 1 with the
  depth-only pass (colour mask off) and the blended pass (no cull), sections in `WorldRenderer.sorted` order.
- **Hooks**: `frame::WorldPass` (`begin_frame`, `record_transfers`, `record_draws`, `end_frame`; `Renderer::set_world_pass`) is called from `submit`. VK6's emulator brackets the frame
  itself (`FrameClient`); where it draws the other passes it calls the same two `record_*` methods at the terrain pass' position. Until it lands the frame holds the terrain only.
- **Seam additions** (GL path unchanged): `TerrainSink::{wants_view, atlas_image, atlas_region, preparer}` (defaults for GL), `PassDraw.{view, depth_only}`, `SectionUpload.prepared`.
  The GL state a native sink cannot read back (camera matrices from `cam_matrix`, the fog `setup_fog` set, the lightmap pixels) is built by the game only when the sink `wants_view`.

**Why.** D4 / 6.3 VK9. Per-section direct draws first (VK10: indirect multi-draw + facing buckets + octree, VK11: compute), with every structure VK10 / VK11 / M1 / LOD need already in place
(`lod` in the table, arenas per region and layer, buffers without per-section state; M1's vertex pulling would index the same 16-byte vertices).

**Decisions to confirm.**
- *Fog distance*: radial (the `GL_NV_fog_distance` look) is the default, `MC_VK_FOG_RADIAL=0` gives planar. The oracle's screens were captured on an NVIDIA GPU: radial matches the golden at a mean difference of
  0.12, planar differs over the far third of the picture (mean 4.8, 5 % of the pixels over 48). A crossroads for the launcher group (AMD / Intel GL shows planar).
- `i16` positions at 1/1024: vanilla's positions are multiples of 1/16 or 1/9-style fractions; the error is at most 0.0005 block. Positions beyond +-32 blocks of the section would clamp (counted in `CompactLayer.clamped`, 0 in every scene).

**Alternatives.** Position as `f32` (20+ bytes, no gain here); facing buckets in v1 (they reorder quads inside a section: equal-depth ties and the translucent blend would change; VK10 does it per
pass where it is exact); a table in device memory (needs a copy per change, the entries never change while in use, so host-visible is enough); wgpu (D5).

**Evidence.** (numbers filled in by the final run, see the report)
- Unit tests: alloc 8, vertex 10, book 9, pass 8, gpu 2, client sink 3 + 2; device tests `tests/terrain.rs` (13, lavapipe, validation 0 / 0 incl. leaks at destruction).
- Look: `tools/scripts/vk9_terrain.py` (12 scenes, PC RTX 4060 Ti and lavapipe), tables in `docs/reports/vk-choices/vk9-terrain/README.md`.
- GL path: `gltrace.py diff` main vs this build (GL selected): see the report.
- FPS: `perf_bench` spin / fly, GL vs Vulkan terrain-only, in the README.

**Not covered / open.** No sky, entities, GUI or particles in the Vulkan frame until VK6 / VK7 (the `WorldPass` hook is the integration point); one translucent pass cannot be sorted inside a
section (vanilla neither); the hand / crosshair / hotbar of the goldens count as differences in the look numbers (upper bound); `MC_VK_CLEAR` and `Renderer::set_clear_override` are test tools.
