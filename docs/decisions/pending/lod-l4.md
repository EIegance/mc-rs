# LOD L4 - decisions (2026-11-04)

Slice L4 of `docs/extensions/lod/PLAN.md`. No wire change (COMPAT stays 13). User 2026-11-04: `lod` is OFF by default (registry row, PLAN section 13 note,
`docs/ref/SETTINGS.md` regenerated); the distance stays 80, `smooth_skies` stays on and follows `lod`.

1. **GPU-driven selection and drawing (render-vk `lod/cull.rs`, `lod/gpu.rs`, `shaders/lod_cull.wgsl`).** Needs `drawIndirectCount` (Device::has_indirect_count);
   without it, or with `MC_LOD_CPU=1`, the L3 path stays (CPU culling, sorting, one instanced draw per section) and runs the *same* hierarchy walk in Rust.
   A section is a slot of a 32768-slot table the GPU holds (8 words: origin, level + arena ids + birth stamp, first/count of solid and water quads). Each
   pass (opaque, water) records into the frame's upload command buffer (outside the rendering scope): staged table copy, zero the control buffer, `cs_cull`
   (hierarchy walk + range + frustum, counts per `arena * 64 + distance bin`), `cs_scan` (offsets inside each arena's segment of the command buffer),
   `cs_scatter` (one `VkDrawIndirectCommand` per survivor: 6 vertices, `firstVertex = slot * 8` so the vertex shader finds the section's origin and level in
   the table, `firstInstance = first quad`). The draw is one `vkCmdDrawIndirectCount` per arena. CPU per frame: dirty table entries (arrivals), 464-byte
   uniform, 3 dispatches, one draw per arena (1-3): constant in the number of sections.
2. **Solid and water quads live in arenas of their own** (a section has two allocations): the water pass is one draw, so its far-to-near order holds across
   the whole scene. Arena sizes 8 / 16 / 32 MiB (then 32), solid budget 256 MiB (the plan's), water 64 MiB; at most 16 arenas a layer (4 bits in the table).
3. **Order** inside an arena: 64 distance bins over the range (20 blocks at 80 chunks), near to far for the solids (early-Z), far to near for the water.
   Inside a bin the order is the GPU's (atomics), so two overlapping water surfaces in one bin can swap between frames (rare, noted).
4. **Level selection on the GPU (the user's ask 2026-11-04).** The client keeps a *pyramid* resident (the selection's leaves + their ancestors up to the top
   level, coarsest requested first) and tells the renderer which column nodes are *ready* (all sections resident) in a 32 K-cell hash the shader probes
   (`NodeSet`; removal leaves tombstones, a rebuild when they pass an eighth). The shader walks the quadtree per section with the frame's camera: drawn =
   ready, not refined, and every ancestor refined; refined = voxel too big (`2^L > quality * d / focal`, the CPU rule of `mc_lod::select`) and all four
   children ready or not needed (wholly under the plan's cover, or beyond the range). Where a finer node is not ready the ancestor stays: no hole while the
   camera moves or a level loads, no overlap (a property test over cameras, with a fifth of the leaves unready and a moved camera). The old
   "replace when ready" removal is gone: coarser levels stay as the fallback; what is under a leaf, out of range or under the cover is dropped with the next plan.
   Cost: +14 % sections resident (the ancestors; measured in the report). `LodTarget` got `plan` / `ready` (default no-ops).
5. **HiZ occlusion: NOT done.** render-vk has no reusable depth pyramid: the terrain's occlusion (`terrain/occlude.rs`) is a two-phase box raster tied to its own
   section list and scope breaks. A LOD HiZ needs a depth pyramid built from the previous frame's depth after the LOD pass (the emulator's depth target is
   not kept between frames today), a previous-frame matrix and a compute test in `cs_cull`; the real chunks' depth only covers the near ring, so most of
   the win would be LOD-on-LOD (mountains hiding valleys). Queued below as G1.
6. **Fade-in: NOT done.** A dither fade-in needs the replaced node kept for 0.5 s (the old removal logic is gone; the pyramid keeps the ancestor, so the
   crossfade is now possible: draw the ancestor opaque and the child dithered in over it). The table already carries a 20-bit birth stamp (1/16 s) per
   section for it. `lod_fade` is not read yet.
7. **Fog (done):** the real chunks' fog moves out to the LOD distance over 1.5 s (smoothstep) when the distant terrain appears or goes, the start from 25 %
   to 75 % of the end with it (`lod_draw::ease_step`, `game.rs`); the far plane jumps at once (the fog hides it). `lod_fog` choices are not read yet.
8. **Level numbers (open item of L3):** see the table in the report; `lod_quality` Balanced stays 2 px. The L0 ring reaching ~770 blocks is what 2 px means
   (voxel 1 block = 2 px at 385 blocks, the next level from 770); the plan's "180 L0 sections" was optimistic by ten. A coarser default (Balanced = 3 or 4 px)
   would cut sections by a factor the report gives; it changes the look, so it is the user's call from the screenshots (pending).

## Further GPU offload (for later slices; expected wins and costs)

| id | what | win | cost / risk |
|---|---|---|---|
| G1 | **HiZ occlusion** in `cs_cull`: depth pyramid (compute, ~0.1 ms at 1080p) from last frame's depth after the LOD draw; test each section's projected box against it with last frame's matrices | 30-60 % fewer drawn LOD sections in hilly terrain (valleys behind ridges), fewer fragments | needs the emulator to keep the depth image alive for a frame (or a copy), a conservative reprojection margin, flicker on fast turns; weak iGPUs without `drawIndirectCount` keep the CPU path |
| G2 | **GPU meshing from voxel data** (compute): upload the 32^3 voxel array (palette-packed, ~8-30 kB) and mesh on the GPU with the same greedy rule | removes the 2 mesh workers' CPU (the fill of 80 chunks took 6 s on 3 threads) and the 36 MB quad upload; sections appear in one frame | a greedy mesher in WGSL is real work (L, shared-memory scans); output size unknown up front (two-pass count + write); must equal `mc_lod::mesh` quad for quad (the CPU mesher stays for the fallback and the tests); weak iGPUs: compute time on the same GPU that draws |
| G3 | **Mesh shaders** where `VK_EXT_mesh_shader` exists (M4 of CLIENT_PERF_VULKAN): one task workgroup per section culls its quads in groups of 64 (back-face by face direction, per-meshlet bounds) and the mesh shader emits quads | cuts the vertex work of hidden faces (590 quads a section include caves): 2-3x fewer vertices on RTX-class GPUs | not on weak iGPUs (no support), so it is an add-on path, not the target; a third pipeline to maintain |
| G4 | **Bindless / one buffer**: one big device-local quad buffer with a sub-allocator (no arena switch), atlas as a bindless array | removes the per-arena draw (1-3 draws, already tiny) and lets one draw cover water + solid; device-local quads (staged upload) instead of host-visible | little gain over L4; matters only with mesh shaders; device-local needs a staging path and a transfer queue slot |
| G5 | **Async compute** for the selection (and G1's pyramid): run `cs_cull` on a compute queue one frame ahead | hides the ~0.1-0.3 ms of compute behind the previous frame's raster on discrete GPUs | integrated GPUs share the same engine, no win; queue-family ownership transfers; the emulator has one queue today |
| G6 | **Quad culling by face direction in `cs_cull`** (split a section's quads by face into 6 sub-ranges at mesh time; draw only the 3 faces that can face the camera) | halves vertices of every section for free (no occlusion data needed) | mesh order change (quads sorted by face: the greedy mesher already works per face); 6 commands per section or a per-face mask in the command |
| G7 | **Impostors for the far L4/L5**: bake a 1-quad-per-column height-field texture | fewer sections past 1000 blocks | a new look; only if L5 sections dominate in the numbers |

Suggested order: G6 (small, safe win) -> G1 (largest win in mountains) -> G2 (CPU and bandwidth) -> G3/G5 only if the real-GPU numbers ask for them.

## Evidence (Azure, lavapipe = software rasteriser: the CPU record ms are real, the GPU / wall ms are indicative only)

Seed 1234567, 161 x 161 chunks voxelized, Balanced (2 px), 960x540, the same scene through the new GPU-driven pass and the L3 CPU path (`MC_LOD_CPU=1` / `set_gpu_driven(false)`),
`crates/client/src/lod_shots.rs` (run with `MC_LOD_SHOT_DIR`). Pictures: `U:/mcwt/reports/lod-l4-shots/` (`lod32.png`, `lod80.png`, `lod80_seam.png`, and `_gpu` / `_cpu`
of each). GPU path vs CPU path: 0 of 518400 pixels differ by more than 6; L4 vs the L3 pictures (`lod-l3-shots/`): 0 differ.

| scene | path | sections drawn / resident | record CPU ms (both layers) | wall ms / frame (indicative) |
|---|---|---|---|---|
| 32 chunks | L3 CPU path | 715 / 2898 | 2.136 | 143 |
| 32 chunks | L4 GPU-driven | 715 / 2898 | 0.038 | 144 |
| 80 chunks | L3 CPU path | 2033 / 8202 | 6.546 | 457 |
| 80 chunks | L4 GPU-driven | 2033 / 8202 | 0.041 | 464 |
| 80 chunks + 12-chunk cover | L3 CPU path | 1897 / 7714 | 5.522 | 438 |
| 80 chunks + 12-chunk cover | L4 GPU-driven | 1897 / 7714 | 0.047 | 469 |

- Target < 0.5 ms at 80 chunks: 0.041 ms. Independent of the section count: 0.007 ms with 500 sections, 0.008 ms with 20 000 (test
  `recording_the_pass_costs_the_same_with_a_few_sections_and_with_twenty_thousand`; the CPU path takes 1.05 ms for the same 20 000, 3022 drawn). Same sections drawn as L3 (2033 at 80 chunks).
- Memory at 80 chunks: 46.2 MB of quads in 8233 sections (L3: 36.7 MB in 6856); the +26 % is the pyramid (ancestors: L2 356, L3 96, L4 32, L5 12 more sections, and 885 more L1
  than the leaves need). Table 1 MB + staging 4 MB + node hash 256 KB + its staging 1 MB + per-pass buffers 5 MB, constant. GPU ms per frame is not measurable on lavapipe (the wall time
  is the software rasteriser's: 460 ms either way); real-GPU ms and a weak-iGPU run are L12's.
- The cull passes themselves (3 dispatches over the slots) are not timed here either; the work is one thread per section (8 K slots at 80 chunks) plus a 1024-iteration scan.

**Level numbers** (select() only, no cover, 80 chunks, same world):

| quality | nodes | sections | L0 / L1 / L2 | farthest L0 node |
|---|---|---|---|---|
| 1 px (Fine) | 5192 | 13753 | 13753 / 0 / 0 | 1280 blocks |
| 2 px (Balanced, now) | 2848 | 6856 | 5426 / 1430 / 0 | 815 blocks |
| 3 px | 1766 | 3917 | 2592 / 1203 / 122 | 557 blocks |
| 4 px (Fast) | 1190 | 2467 | 1550 / 699 / 218 | 429 blocks |

Balanced at 3 px would cut the sections by 43 % and keep L0 to about 560 blocks; at 4 px by 64 % (429 blocks). That is a look decision (silhouette steps of 3-4 px at the L0/L1 border,
textures are already averaged there): left at 2 px for the user to choose from the screenshots (they are `lod80.png` for 2 px; a 3 px / 4 px set can be made with `ViewParams::quality_px`).

## Tests
render-vk: `lod/cull.rs` (unit: entry packing, uniform layout, reference culling, bins and order, segments, node hash incl. tombstones, rebuild, dirty cells, the hierarchy walk,
unready children, cover / range exemptions), `tests/lod.rs` (walk = `mc_lod::select` leaves with all nodes ready, no hole / overlap with a fifth unready and a moved camera; GPU pass =
reference on the device incl. order and the CPU path's picture; full table; empty / cleared renderer; CPU record cost at 500 vs 20 000 sections; the 5 L3 scenes on the GPU path),
validation layer 0 errors. mc-lod: pyramid and unwanted_pyramid (75 pass). client (`--features vulkan`): view tests (pyramid, ready announcements, plan info), fog ease (29 pass).

## Found on the way
lavapipe (Mesa LLVM JIT) segfaulted on a first version of the hierarchy shader with the probe loop inlined at several call sites; the shader now has one probe site per
section (`keeps_node` in `lod_cull.wgsl`). Worth knowing if a driver ever shows the same: the symptom is a crash at the first dispatch, not a wrong picture.
