## D-pending: SOD-7 - the translucent terrain pass on the GPU in the game's order (`vk_gpu_translucent`, default on)

**What.** Vulkan native terrain only. The blended translucent pass (water, ice) and its depth-only twin get their draw commands from an **ordered
compaction** on the GPU (`render-vk` `gpuorder.rs`, `shaders/terrain_order.wgsl`) instead of VK10's CPU list (and, for the depth-only pass, instead of
VK11's unordered atomic append). Option `vk_gpu_translucent` (file key, in-game row on the Performance page, launcher checkbox, applies live,
`MC_GFX_VK_GPU_TRANSLUCENT`, `MC_VK_TERRAIN_GPU_TRANSLUCENT`); default **on**; needs `drawIndirectCount`, not `gpu_culling`.

**How.** The CPU filters the game's list (layer present, vertices in the arena, region has an arena) and cuts it into *segments* = runs of entries in one
region (one vertex buffer). Three dispatches: `cs_flag` (frustum test as VK11's, a 0/1 "draws" flag per entry, inclusive Hillis-Steele scan in the
workgroup, group totals), `cs_scan` (one workgroup, chunked, exclusive scan of the totals), `cs_scatter` (each drawing entry writes its command at
`segment first + (its place in the list - its segment's place)`; a segment's last entry writes the segment's count at `first`). The draws are one
`vkCmdDrawIndexedIndirectCount` per segment with fixed offsets `first * 20` / `first * 4`, in list order. A translucent layer makes one command per
section (no facing buckets are dropped), so the scan counts sections. **Nothing is sorted**: the quad order inside a section is the mesher's, the
section order is the game's `sortedChunks`.

**CPU trims (exact).** A run whose vertex box (the layers' i16 bounds + origin, as the shader's) is beyond a frustum plane by the shader's margin is left out
(every section in it would be culled); runs of one region that a left-out run separated are joined again (as the CPU path joins them); a region without
an arena or wholly outside is skipped; the depth-only pass and the blended pass of the game's flow list the same sections for the same camera, so the
second one draws the first one's plan (no second list, no second dispatch).

**Why the depth-only pass too.** With VK11's unordered append the depth-only water pass flipped a coplanar tie of two sections in 4 pixels of one pose of
a random scene (test `a_ghost_a_stale_handle...`); in list order the picture equals the CPU path's.

**Evidence.**
- `MC_GFX_DIFF=vk_gpu_translucent` (`tools/scripts/translucent_diff.py`), `--gpu-culling off` (deterministic opaque pass), Vulkan, RTX 4060 Ti: water, view_water,
  view_water_up, water_noao, ice, mv_water0/5/S0, explore, forest: 300-500 random cameras each (seeds 5, 7, 9, 11; radius up to 40): **all identical**
  (about 10 000 cameras). Stained glass does not exist in 1.6.4 (glass is layer 0). With VK11's opaque pass on (default) explore/ice show 1 pixel in 1-2 % of cameras,
  also with a no-op toggle (`particle_culling`) at the same cameras: the unordered opaque append, not this change (`graph_diff.py` notes the same).
- Look gate (`screens` with `MC_GFX_RENDERER=vulkan`), option off vs on: the 8 scenes' screenshots are byte-identical, same mismatch against the golden.
- `render-vk` tests: commands of the GPU = the Rust twin (`reference_section`) in list order for 40 random poses over 6 regions, both passes; 33 000-entry list
  (258 scan groups); ghosts, stale handles, duplicates; growing lists; emulator frame (gl-stub, `MC_EMU_THREAD` both); pictures vs the CPU path. Validation layer
  clean. `model()` (the three kernels' arithmetic) vs the sequential order over 33 list shapes. Mutants `tests/mutants/sod7.py`: 40, 34 killed, 6 survived:
  the unreachable `total > index_quads` guard, two buffer-size minimums (a 4 KiB floor), the readback clamp, and two `model()` mutants that only the lib tests see (a seventh, the plan shared without comparing the lists, is killed by
  `two_translucent_passes_of_one_camera...`, added after the run).
- Bench `terrain_bench` (PC, 1280x720, 5 interleaved rounds, medians; the user's game and other agents' runs were on the PC): terrain passes' CPU
  (`record_us`) ocean view 16 **162 -> 121 us**, ocean view 24 **377 -> 253 us**, 1-in-8 water 20: 186 -> 140; frame 0.59 -> 0.56 / 1.21 -> 1.03 / 0.70 -> 0.65 ms;
  GPU 0.18 / 0.39 / 0.26 ms unchanged. Real client (`translucent_bench.py`, bench world, 3 interleaved rounds, ~160-260 water sections in view): `record` **-13..-17 %**
  (81 -> 68, 132 -> 110, 87 -> 75, 105 -> 89 us), render thread and frame within noise (+-10 %), GPU +-0.1 ms noise, draw calls +75..+155.

**Cost / not done.** Draw calls rise (a segment is drawn even when the shader culls all of it): one vertex buffer per region is what forces it. A single
translucent arena (or buffer-address vertex pulling, M1) would make the pass one call. The saving is small where little water is in view (150-250 sections); it
grows with the list (ocean: -25..-33 % of the terrain passes' CPU). Not tried: a GPU-side segment skip, coarser CPU boxes.
