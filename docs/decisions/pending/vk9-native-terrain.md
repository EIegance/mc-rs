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

**Evidence.**
- Unit tests: alloc 9, vertex 10, book 9, pass 8, gpu 2 (render-vk); client: sink 3 + `render_world` 2. Device tests `crates/render-vk/tests/terrain.rs` (13, lavapipe, validation 0 / 0 incl. leaks at
  destruction). `testpar --profile release -p render-vk -p client --features vulkan,render-vk/gl-stub`: 789 passed, 0 failed; render-vk alone 95 passed.
- Look (`tools/scripts/vk9_terrain.py`, tables and PNGs in `docs/reports/vk-choices/vk9-terrain/README.md`): 12 scenes on the PC (RTX 4060 Ti), 6 on lavapipe, validation 0 errors / 0 warnings every run;
  terrain-only mean abs difference 0.04-0.16 on the scenes without entities, > 48 on 0.00-0.22 % of the pixels (the largest figures are entities / the water overlay the frame does not draw yet).
- GL path: `gltrace.py diff` main (8c110834, `gl-trace`) vs this build (`gl-trace,vulkan`, GL selected), 40 scenes, GCP Xvfb + llvmpipe: `GLTRACE OK 40/40`. First run: 6 scenes differed, `view_water` for real
  (my fog record called `has_nv_fog_distance()` -> `glGetString` where the original does not; fixed: the radial flag is taken where the original asks), the other five were the known wall-clock flakes
  (frame count / progression); re-recording the 8 scenes that had differed in either pair, twice: `GLTRACE OK 8/8` both times.
- FPS (perf_bench spin / fly, 3 interleaved rounds, medians, uncapped): GL 546 / 633 fps, Vulkan terrain only 1339 / 1098 (frame holds the terrain only: head-room, not a like-for-like gain).
- Mutants (`tests/mutants/vk9.py`, 26, Oracle VM): 21 killed, 2 do not compile (bad mutants), 3 survive and are equivalent: the unused fourth lane of the camera fraction (`0.0` -> `0.1`), the table grow test at
  equal size (only the capacity differs), the index buffer sized 25 instead of 24 bytes a quad (a bigger buffer, same copy).
- `remote.py clippy --vm gcp`: CLIPPY OK. With `client/vulkan` the tree reports `large_enum_variant` in `screen.rs` (`Action::StartWorld`, not touched here; main has no `vulkan` feature to compare with).

**Not covered / open.** No sky, entities, GUI or particles in the Vulkan frame until VK6 / VK7 (the `WorldPass` hook is the integration point); one translucent pass cannot be sorted inside a
section (vanilla neither); the hand / crosshair / hotbar of the goldens count as differences in the look numbers (upper bound); `MC_VK_CLEAR` and `Renderer::set_clear_override` are test tools.
