## D-pending: GPU-driven culling of the native terrain (VK11)

**What.** `render-vk/src/terrain/gpucull.rs`, `shaders/terrain_cull.wgsl`, hooks in `renderer.rs` / `book.rs`; key `gpu_culling=on|off` (`gfx_options.rs` block, launcher checkbox + `rust-graphics.txt` line, env `MC_GFX_GPU_CULLING`;
render-vk `MC_VK_TERRAIN_GPU=0|1`). Not vanilla (Vulkan track). Default **on** (the bench shows a gain, below); a device without `drawIndirectCount` (core in Vulkan 1.2, now enabled in `device.rs`) uses VK10's CPU lists, which stay selectable.
- **Table.** A second GPU table, 36 words per section (`pack_entry`): origin, **`lod` (honoured: a pass draws LOD 0 only, CPU path too)**, per layer first vertex, region slot, bucket plane bounds, vertex bounds, quads per bucket. Written when a section is uploaded; the draw table
  of VK9 is untouched. `Book` gives regions dense slots (reused when a region goes), per-layer section counts and a per-slot layer mask.
- **Pass.** Per queued pass: the game's list (so C1 occlusion stays the game's decision; filtered on the CPU to live sections that have the layer and are in the arena, one byte read each) -> `cs_main`, one invocation per section: LOD, frustum (the octree's
  planes and 0.25 block margin on the vertex bounds), facing buckets (opaque only, 0.05 margin, adjacent drawn buckets merge: <= 4 commands) -> `atomicAdd` on the region's counter, commands into the region's segment (`4 x sections`). `vkCmdFillBuffer` zeroes the
  counters first. One `vkCmdDrawIndexedIndirectCount` per region (the CPU skips regions whose box is outside). The shader's maths is `reference_section` in Rust, `f32` operation for operation.
- **Where.** The compute is recorded outside the rendering scope: `record_transfers` (WorldPass flow) or the emulator's `upload_cmd` (`draw_pass_in_frame`); buffers per frame slot and pass; descriptors **rewritten on every record**.
- **Translucent order.** The opaque and the depth-only pass are on the GPU (order-insensitive). The **blended translucent pass stays on VK10's CPU path**: the atomic append is unordered and vanilla's back-to-front order across region arenas would need a prefix-sum
  compaction; the CPU draws of a GPU-culled frame use count draws too (below).

**Why.** D4 / 6.3 VK11: the CPU hands over a list instead of testing and building commands; the table has the room for M2 (a per-section visibility buffer next to the list) and for LOD (`lod` is in the entry and the uniform).

**Alternatives.** Persistent visibility bits instead of the list (the list is the game's C1 result and costs 4 bytes a section); a prefix-sum compaction for deterministic order (3 dispatches; ties are 1 pixel, below); hole-filled commands in list order (zero-index draws cost
~10-20 ns each); the cull table in device memory with dirty-range copies (next: GPU time +0.05-0.07 ms on the dense scene is the host-visible reads).

**Found on the way.** (1) A cache of descriptor writes by buffer handle made the device lost on the PC: a destroyed and re-made buffer gets the old handle. (2) Mesa lavapipe draws a plain `vkCmdDrawIndexedIndirect` that follows an indirect-count draw wrongly (211 of 12288
pixels, validation clean, NVIDIA fine); with the GPU culling on, the CPU-made passes use `vkCmdDrawIndexedIndirectCount` too (count in the ring). (3) The GPU's command order inside a region is not the game's: two coplanar faces of different regions tie in depth, the later draw
wins. 15 of 17 terrain scenes are byte-identical to the CPU lists; `water` and `water_noao` differ in one pixel by 3/255 (reversing the CPU path's region order gives the same pixel).

**Evidence.**
- GL: `gltrace.py` GCP Xvfb + llvmpipe, base 8ffe8e3b `gl-trace` vs 299beaf7 `gl-trace,vulkan` (GL selected): `GLTRACE OK 40/40`; base vs base2, new vs base2, new vs new2 `OK 40/40` too.
- Tests (GCP release, lavapipe, validation 0 / 0 incl. leaks): `-p render-vk` 308 (unit: packing, std140 block, reference vs VK10's `section_commands` + f64 frustum over 16 000 random sections, <= 4 commands, regions slots, layer masks; device: the compute pass makes the commands of its
  Rust twin over 60 poses, pictures identical to the CPU lists over 24 poses x 6 option sets, overflow, removal / slot reuse, buffers growing, LOD, 14 000 sections in 14 regions, the emulator's frame with the GPU culling: 4 `*_with_the_gpu_culling`); `-p render-vk -p client -p launcher
  -p render-gl` 1133, with `client/vulkan,render-vk/gl-stub` 1204; `-p mc-server -p mc-core` 829; all 0 failed. The same render-vk tests on the PC (RTX 4060 Ti, validation 1.4.357, `MC_VK_REQUIRE=1`): 272 + 41 + 5 + 5 + 10 + 10 + 25 passed, 0 / 0. Clippy: `remote.py clippy --vm gcp` CLIPPY OK; `-p render-vk -p client -p launcher
  --features client/vulkan,render-vk/gl-stub --all-targets -D warnings -A large_enum_variant` clean.
- Look (PC, validation on, 17 scenes, GPU culling on vs off): 15 identical, 2 differ by one pixel (3/255), validation 0 / 0 in all.
- FPS (`perf_ab`, 3 interleaved rounds, medians, 1280 x 720 uncapped; spin / fly): view 10: GL 1046 / 816, VK10 1431 / 1080, **VK11 1560 / 1183**; view 16: GL 640 / 533, VK10 1075 / 846, **VK11 1224 / 941** (1 % low 302 / 252 and 252 / 216 vs 300 / 238 and 242 / 210).
  Terrain CPU per frame (`record_us`, medians of 3 runs): view 10 **103 -> 36 us**, view 16 **152 -> 47 us**. Dense scene (`terrain_bench`, 8405 sections): record 525 -> 157 us, frame 0.76 -> 0.47 ms (1308 -> 2145 fps), GPU 0.16 -> 0.21 ms; 2205 sections: 149 -> 57 us,
  0.29 -> 0.28 ms, GPU 0.07 -> 0.14 ms.
- Mutants (`tests/mutants/vk11.py`, 39, Oracle VM): 35 killed, 4 survive and are equivalent: the index-buffer guard `total > index_quads` (unreachable: the index buffer grows to the largest uploaded section first), the shader's 0.01 block box slack sign, the room per region from
  `sections` instead of `layer_sections` (a bigger buffer), the 4-byte count slot made 8 (padding).

**Open.** Device-local cull table; the blended pass on the GPU (needs an ordered compaction); M2's two-phase Hi-Z feeds a visibility buffer next to the list; the command order tie above.
