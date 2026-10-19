## D-pending: indirect multi-draw, facing buckets and a region octree for the native terrain (VK10)

**What.** `render-vk/src/terrain/{draw,octree}.rs` + `renderer.rs`; not vanilla (Vulkan track). Per pass, for each section of the game's list:
- **Octree** (`octree.rs`): the pass' frustum (GL `proj * model_view`, Gribb-Hartmann planes) against the region box (8 x 8 columns x 16 sections), two levels of 2 x 2 x 2 cells under it, then the
  section's own vertex bounds (kept per layer by `compact`). Out = beyond one plane by > 0.25 block, where the GPU clips everything. The game keeps a section "visible" up to 16 frames after it left
  the view (vanilla's staggered `cullChunks`), so its list holds sections to cull. Node boxes are the cell + 1 block; a section whose bounds leave its cell by > 0.9 block is tested alone, so the
  tree answers exactly what testing every section answers (unit test, 120 000 random sections).
- **Facing buckets** (`vertex.rs`): the opaque / cut-out layer is stored sorted by facing (+X +Y +Z -X -Y -Z, then the rest), stable inside a facing; per facing the nearest plane. A bucket is skipped
  when the eye (inverse model-view, in the section's frame) is behind its nearest plane by > 0.05 block: GL culls every such quad. A quad is axis-aligned only if both its triangles face the same way. The
  translucent layer keeps the mesher's order (blending) and is never skipped (no face culling there).
- **Indirect commands** (`draw.rs`): `VkDrawIndexedIndirectCommand`s (first instance = table slot) built on the CPU into a per-frame-slot ring (chunks, merged next frame), adjacent drawn buckets of a section
  are one command, one `vkCmdDrawIndexedIndirect` per run of one region's arena. Opaque / depth-only passes are drawn region by region; the translucent colour pass keeps the game's order (runs of one
  arena). Needs `multiDrawIndirect` + `drawIndirectFirstInstance` (now enabled in `device.rs`, `caps.rs`); else plain `vkCmdDrawIndexed` per command.
- Stats (`DrawStats`, F3 lines 116 / 126 / 136 px under vanilla's, only with the native terrain): sections drawn / listed / culled, regions out, calls, commands, quads drawn / back-facing skipped, record ms.
  Env (tests, benches; the picture never changes): `MC_VK_TERRAIN_{INDIRECT,BUCKETS,CULL,GROUP}=0`, `MC_VK_TERRAIN_LOG=1` (stats every 100th frame).

**Why.** D4 / 6.3 VK10; the section shapes, ring and per-region arenas are what VK11 (compute culling, `DrawIndirectCount` over the same commands) and M1 / M2 build on.

**Alternatives.** Bucketing the translucent layer (changes blending); skipping by the section's box instead of per-bucket planes (fewer skips); `DrawIndirectCount` now (counts are known on the CPU, VK11 needs it); a region test inside the game's
`render_pass` loop (client file; the loop only does flag lookups, so not worth the seam); one call per layer (arenas are per region).

**Evidence.**
- GL: `gltrace.py` GCP Xvfb + llvmpipe, base e8cb628e `gl-trace` vs this `gl-trace,vulkan` (GL selected), 40 scenes: `GLTRACE OK 40/40`; base vs base2 and new vs base2 `OK 40/40` too.
- Look (PC RTX 4060 Ti, validation 1.4.357): 28 terrain scenes, VK10 frames **byte-identical** to the same exe with the four switches off (VK7b's draws); vs vanilla goldens the VK7b numbers (plains 0.473 %, forest 0.576, water 0.793,
  view_water 4.517 ...); validation 0 errors / 0 warnings in all. `terrain_bench --validation` 0 / 0.
- Tests: render-vk 291 (unit: octree vs brute force, bucket sort, command building, eye; `tests/terrain.rs` lavapipe, validation 0 / 0: all option combinations give the same picture over 24 random cameras, a back-facing
  bucket is skipped / a section behind the camera culled, 14 000 commands over two ring chunks, translucent order across regions); `-p render-vk -p client -p render-gl -p launcher` 1115, with `client/vulkan,render-vk/gl-stub` 1182;
  `-p mc-server -p mc-core` 829; all 0 failed. Clippy: `remote.py clippy --vm gcp` CLIPPY OK; `-p render-vk -p client --features client/vulkan,render-vk/gl-stub --all-targets -D warnings` clean except
  the known `large_enum_variant` of `screen.rs` (`-A` for it).
- FPS (`perf_bench`, PC, 3 interleaved rounds, medians, 1280 x 720 uncapped; "VK7b" = this exe with the four switches off): view 10 spin / fly: GL 1035 / 818, VK7b 1468 / 1111, VK10 1448 / 1099;
  view 16: GL 485 / 441, VK7b 1132 / 876, VK10 1114 / 868. **No gain on the bench world** (it lists ~300 sections a frame: 0.07 ms of CPU either way; 42 % of the quads are skipped but the GPU is not the limit).
  Dense synthetic scene (`examples/terrain_bench`, 8405 sections, 2.1 M quads, camera turning; record = CPU us in the terrain passes, wall = frame): per-section 891 us / 1.74 ms; + indirect 655 / 1.51 (10 507 draws -> 1032 calls);
  + octree 500 / 0.81 (72 % of sections culled); + buckets 519 / 0.76 (45 % of the remaining quads skipped). 2205 sections: 212 -> 147 us, 0.48 -> 0.28 ms.
- Mutants (`tests/mutants/vk10.py`, 25, Oracle VM): 23 killed, 2 survive and are equivalent: the cell index with y and z swapped (still one slot per cell), the plane read from corner 1 instead of corner 0 (a flat quad has one plane).

**Open.** The game still builds the full list and looks up each section's visibility flag; M2 / VK11 would take it over. Per-section cost is ~48 ns (cache misses on `SectionRec`); an SoA table would be next.
