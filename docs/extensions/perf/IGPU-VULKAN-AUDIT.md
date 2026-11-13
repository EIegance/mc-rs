# IGPU-VULKAN-AUDIT - the Vulkan renderer against the vendor guides for weak integrated GPUs (audit, 2026-11-10)

Read-only audit of `crates/render-vk` (and the client's wiring) against Intel's Xe-LP optimisation guide, AMD's RDNA performance guide and
memory notes, the Khronos / Arm Vulkan samples and best-practice pages. Target: Intel UHD 620 / Iris Xe, AMD Vega 8 / RDNA2 APUs (UMA, one power
budget, ~1/10 of the RTX's bandwidth), without slowing the RTX 4060 Ti. Related plans: `GPU-PLAN.md` (GP-0, GP-4 T-2, GP-6), `CLIENT-PLAN-2.md`
(P-0, MAP-TEX, SPIN-UMA). Items already planned there are referenced, not repeated.

"Same picture" tiers as CLIENT-PLAN-2: **T0** byte-identical, **T1** accepted coplanar ties, **T2** visually lossless (user decides).
Sizes: S < 1 day, M 1-3 days, L a week+. Gains are **estimates for a UHD 620 / Vega 8 at 1080p** unless marked measured.

## 0. Measuring without an iGPU (stand-ins)

The PC has a Ryzen 9 5950X (no iGPU) and the RTX 4060 Ti; the GCP VM has no GPU. No laptop (user). So every item names its stand-in:

| stand-in | what it reproduces | what it misses | use for |
|---|---|---|---|
| `gpu_gate.py run --proxy 4k` (3840x2160 on the RTX) | pixel-bound frame, as an iGPU at 1080p | NVIDIA's own early-Z / fast-clear / timestamp behaviour; UMA | clears, overdraw, fragment ALU |
| `gpu_gate.py --proxy locked` + `nvidia-smi --lock-memory-clocks=<lowest>` (admin) | low bandwidth (closer to dual-channel DDR4) | UMA sharing with the CPU | clears, uploads, store ops |
| **RGA** (AMD Radeon GPU Analyzer, offline, needs no AMD GPU) on the built SPIR-V, targets `gfx90c` (Vega APU), `gfx1035` (680M) | VGPR / SGPR count, occupancy, spills per entry point | timing | shader-variant items (I-6, I-9) |
| `MC_EMU_PROFILE` counters (`pass_breaks`, clears) + the flight record's `rt_breaks` (P-0) | how often a cost happens per frame | the cost | every item: count first |
| P-0's `igpu_capture.py` on a borrowed iGPU machine (decision D1) | the real thing | - | the default-on decisions |

Rule: an item whose gain depends on vendor behaviour the RTX does not share (I-1, I-3) is **not** judged by the RTX proxy: SOD-10 already showed
"no gain on the RTX" for exactly that reason. Those need the iGPU capture or ship as an `auto` default keyed on `PhysicalDeviceType::INTEGRATED_GPU`
(user decision).

## 1. Ranked findings

| # | finding | where | gain (iGPU est.) | picture | size |
|---|---|---|---|---|---|
| I-1 | Opaque terrain is shaded with `discard` in the shader: no early-Z on AMD (late Z with discard + depth write), front-to-back order wasted. `vk_solid_split` exists but is off | `mc-settings/src/registry.rs:528`, `terrain.wgsl:434-447` vs `:537` | 0.5-3 ms in terrain-heavy views (AMD APUs most) | T0 (SOD-10 diff: identical) | S (default `auto` for iGPU) |
| I-2 | Every frame starts with a `loadOp CLEAR` and is then cleared again by the game's `glClear(COLOR|DEPTH)` through `vkCmdClearAttachments` (full screen, fog colour): a second, non-fast clear; two more depth clears mid-frame | `emu/mod.rs:265`, `emu/rec.rs:195-241`, `emu/rec.rs:768-817`; vanilla `GameRenderer.java:815`, `:950`, `:1190` | 0.2-0.6 ms a frame | T0 | S-M |
| I-3 | GPU timestamps are on in normal play (flight recorder default on): bottom-of-pipe stamps round every terrain / LOD / water / particle pass **and every entity flush**; on Intel each is a PIPE_CONTROL with a command-streamer stall | `client/src/vk_backend.rs:567-571`, `emu/gpass.rs:119-142`, `entities/mod.rs:418`, `:499`; `registry.rs:1302` | 0.1-1 ms with crowds (Intel); ~0 on AMD / RTX | T0 | S |
| I-4 | UMA: every arena is `MemoryLocation::GpuOnly`, which gpu-allocator maps to the **first** DEVICE_LOCAL type (not host-visible on Intel / AMD), so every upload goes CPU -> staging -> `vkCmdCopyBuffer` -> arena: the bytes cross the shared bus three times. Also no `VK_EXT_memory_budget` (AMD APU carve-outs are 512 MB-2 GB) | `terrain/renderer.rs:1850-1856`, `:1913`, `:2241-2245`; `lod/gpu.rs:100-205`; `entities/mod.rs:518`; `caps.rs:473-483` (UMA is detected, never used) | 0.2-1 ms on streaming frames (= GP-6) | T0 | M |
| I-5 | Each `glTexSubImage2D` into a texture records its own barrier pair (FRAGMENT_SHADER\|TRANSFER\|TOP -> TRANSFER, then TRANSFER -> FRAGMENT): N animated sprites / maps = 2N barriers, each a pipeline drain on Intel | `emu/gpu.rs:333-380`, called from `emu/rec.rs:840-860` | 0.05-0.3 ms (more with map walls, with MAP-TEX) | T0 | S |
| I-6 | One terrain fragment entry point carries the worst path (AF tap loop, tile clamp, glow, fade): the register allocation covers it even when mips / AF / glow are off (the defaults), which can force SIMD8 on Intel and lower occupancy on RDNA | `terrain.wgsl:320-447`, `:537-560` | 0-25 % of the terrain fragment time (if RGA / IGC show the drop) | T0 (same ops, same order) | M |
| I-7 | MSAA (when on): colour and depth STORE on every scope and the AVERAGE resolve on every scope end, so each scope break resolves the whole frame again | `emu/rec.rs:209-233`, `post/mod.rs:128-140` | with MSAA on: 0.3-1 ms per extra break; 0 when off (default) | T0 | M |
| I-8 | Terrain draws use a 32-bit shared quad index buffer; with `vertex_offset` per draw a run never needs more than 65 535 vertices if runs are cut at 16 384 quads | `terrain/renderer.rs:2919`, `:2936`, `:2234`; `terrain/draw.rs:29-98` | -12 B of fetch per quad (88 -> 76 B with palette vertices): small, vertex-bound views only | T0 | S-M |
| I-9 | The emulator's single `fs_main` contains `discard` (alpha test) for every draw, also those with GL_ALPHA_TEST off: early depth write is lost for them (AMD) | `emu.wgsl:343-389` | small (entities, hand, block outline) | T0 | S-M |

## 2. Items

### I-1 Early-Z for opaque terrain on integrated GPUs (`vk_solid_split` = `auto`)
- **Guideline.** AMD: "Avoid `discard` in long running shaders when there are other paths" ([RDNA performance guide](https://gpuopen.com/performance/),
  Pixel shaders). Intel: kill operations interact with surface compression and depth; prefer depth-test paths without them
  ([Xe-LP guide](https://www.intel.com/content/www/us/en/developer/articles/guide/lp-api-developer-optimization-guide.html), Anti-Aliasing /
  HiZ notes). A shader that may discard and writes depth makes the GPU defer the depth write past the shader, so `vk_opaque_front_to_back`
  (on) cannot reject hidden fragments early.
- **Code.** `fs_main` (`terrain.wgsl:434`) has two `discard`s and shades all layer-0 quads unless `vk_solid_split` is on; `fs_solid` (`:537`) is the
  discard-free entry point. Default off (`registry.rs:528`) after RTX numbers only (`docs/decisions/pending/sod10-solid-split.md`: "Kept for possible gains on
  integrated GPUs ... Not measured there").
- **Change.** Choice `off / on / auto`, `auto` = on when the device is `INTEGRATED_GPU`, default `auto` (user decision). Second step (M): widen the
  solid class (only ~30 % of quads qualify): quads whose texels are opaque at the levels actually sampled (mips off: level 0 only).
- **Picture.** T0 (SOD-10's 10 scenes x 2 seeds x 2000 cameras identical).
- **Measure.** iGPU capture `g_terrain` A/B (`solid_split_bench.py`). The RTX proxy is not valid (NVIDIA keeps early-Z with discard). RGA shows nothing
  here (a fixed-function effect).
- **Size.** S.

### I-2 Fold the game's full-screen clears into load ops
- **Guideline.** Intel: "use `VK_ATTACHMENT_LOAD_OP_CLEAR` to get hardware fast clears" (Xe-LP guide, Optimizing Clear, Copy, and Update).
  AMD: "Fast clears require full image clears", depth fast clears need 0 or 1 ([RDNA guide](https://gpuopen.com/performance/), Clears). Arm / Khronos:
  `LOAD_OP_CLEAR` is free, `vkCmdClearAttachments` writes the clear value like a draw
  ([Arm load/store ops](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/picking-the-most-efficient-load-store-operations),
  [Khronos TBR guide](https://docs.vulkan.org/guide/latest/tile_based_rendering_best_practices.html)).
- **Code.** `begin_frame` opens the scope at once with CLEAR black / depth 0 (`emu/mod.rs:265`, `emu/rec.rs:195-206`). The game then calls
  `glClear(16640)` with the fog colour (`GameRenderer.java:815`), which `Inner::clear` (`emu/rec.rs:768-817`) records as a full-rect
  `vkCmdClearAttachments` (colour + depth) inside the open scope; the depth-only clears before the hand (`:950`) and the GUI (`:1190`) follow the same
  path. The Render Scale / AA bracket does the same on the world target (`world_target.rs:631` then the game's clear). Intel's driver fast-clears at
  the start of a rendering scope; a clear inside it is, as far as the public guides say, a slow full-surface write (8 MB colour + 8 MB depth at 1080p).
- **Change.** Lazy scope: `begin_frame` does not open the scope; the first command that needs it opens it. When that first command is a whole-target
  `glClear` (scissor off, full colour / depth masks), its values become the load ops (`CLEAR` with the fog colour and `1 - clear_depth`) and no
  `vkCmdClearAttachments` is recorded; otherwise the scope opens with today's CLEAR black / 0. Same for `world_begin`. The two mid-frame depth clears:
  keep `vkCmdClearAttachments` first, and only if the iGPU capture shows them costing, end the scope and reopen it with depth `CLEAR` (colour `LOAD`);
  that is a scope break, so measure both.
- **Picture.** T0: the same clear values reach the same pixels (the clear colour is a float either way; the screens harness proves it).
- **Measure.** Count: `MC_EMU_PROFILE` clears per frame (expect 1 full + 2 depth). Time: `--proxy locked` (low memory clock) GPU ms of the whole frame,
  A/B; then the iGPU capture.
- **Size.** S-M (the scope-opening paths: `begin_rendering`, `native_pass`, `clear`, `world_begin`, texture uploads that end a scope).

### I-3 Fewer GPU timestamps on integrated GPUs
- **Guideline.** Intel: "Each barrier generally results in a cache flush or GPU stall operation" (Xe-LP guide, Resource Barriers); Intel's driver
  writes an end-of-pipe timestamp with a PIPE_CONTROL and a command-streamer stall
  ([Mesa ANV commit, 2022](https://lists.freedesktop.org/archives/mesa-commit/2022-March/130759.html)); a bottom-of-pipe stamp waits for all earlier work,
  like an ALL_COMMANDS barrier ([Khronos pipeline barriers sample](https://docs.vulkan.org/samples/latest/samples/performance/pipeline_barriers/README.html)).
- **Code.** `gpu_timer` is on whenever the flight recorder is (`vk_backend.rs:567`), and the recorder defaults on (`registry.rs:1302`). Then `gpass::stamp`
  (`emu/gpass.rs:119-142`) writes a BOTTOM_OF_PIPE pair round each terrain, LOD, water and particle pass and round **each entity flush**
  (`entities/mod.rs:418`, `:499`; up to 512 stamps a frame). The module comment's "no extra flush" holds for the emulator's batches, not for the GPU.
- **Change.** On `INTEGRATED_GPU` devices with the recorder on and `MC_GPU_TIMER` unset: keep the frame pair (`frame.rs:1034`, `:1162`), and write the
  per-pass marks on one frame in 16 (the record still gets `g_*` columns, sampled), and one pair round all entity flushes of a frame instead of one per
  flush. Gate runs (`MC_GPU_TIMER`) keep every mark.
- **Picture.** T0 (timestamps draw nothing).
- **Measure.** Not with the GPU timer itself (it is the thing removed): PresentMon "GPU busy" / frame time A/B on the iGPU capture, scene `par_near_150`.
  On the RTX: count the stamps per frame (expect hundreds in crowds) as the proxy.
- **Size.** S.

### I-4 UMA memory path (sharpens GP-6) and a memory budget
- **Guideline.** UMA devices expose DEVICE_LOCAL | HOST_VISIBLE memory; write such resources in place and skip the staging copy
  ([VMA usage patterns](https://gpuopen-librariesandsdks.github.io/VulkanMemoryAllocator/html/usage_patterns.html),
  [AMD: Using Vulkan device memory](https://gpuopen.com/learn/vulkan-device-memory/),
  [Vulkan memory types on PC](https://asawicki.info/news_1740_vulkan_memory_types_on_pc_and_how_to_use_them)). Write upload memory sequentially with
  `memcpy`, "Never read from it"; budget 80 % and watch budget changes (RDNA guide, Memory / Copying).
- **Code.** gpu-allocator's `GpuOnly` asks only for DEVICE_LOCAL and takes the first matching type
  ([source](https://github.com/Traverse-Research/gpu-allocator/blob/main/src/vulkan/mod.rs), `find_memorytype_index`), which on Intel and AMD iGPUs is the
  non-mappable type 0; it has no out-of-memory fallback (only `CpuToGpu` retries). Terrain arenas (`renderer.rs:1850-1856`), palettes (`:1892`), the index
  buffer (`:2234`), LOD buffers (`lod/gpu.rs:100-205`) and entity meshes (`entities/mod.rs:518`) are `GpuOnly`, filled through the per-slot staging
  buffer (`:1913`) and `vkCmdCopyBuffer` (`:2241-2245`). `caps.memory.device_local_host_visible_bytes` (`caps.rs:473-483`) is computed and unused.
- **Change.** A `Device::upload_location()`: `CpuToGpu` (which lands on DL|HV|HC on UMA) when the device is integrated and the DL|HV heap is the
  device-local heap, else `GpuOnly`. Arenas then take mapped writes of the section bytes at upload time; frames in flight never read a range being
  written (the book frees ranges only after their frame slot's fence, as the staging slots rely on now: check `retire`). Growth copies stay GPU copies.
  Add `VK_EXT_memory_budget` (optional extension) and log heap usage in the flight record; on AMD APUs a full carve-out heap makes `GpuOnly` fail
  instead of spilling.
- **Picture.** T0 (same bytes; the terrain check mode `check.rs` compares arenas).
- **Measure.** Correctness on the RTX (ReBAR gives a DL|HV type: force the path with an env var). Gain only on the iGPU capture (`load_hitch_bench.py`,
  frame-time spikes while streaming); the RTX shows none by construction.
- **Size.** M.

### I-5 Batch the texture-upload barriers
- **Guideline.** "Batch barriers", "Avoid command buffers containing only barriers" (Xe-LP guide); "Barriers can drain the GPU of work", batch them into
  single calls (RDNA guide, Barriers).
- **Code.** `Gpu::record_copy` (`emu/gpu.rs:333-380`) records barrier, copy, barrier for each `glTexSubImage2D` (`emu/rec.rs:840-860`): the animated
  sprites every tick, the lightmap every frame, every map drawn (CLIENT-PLAN-2's MAP-TEX). Uploads into `upload_cmd` (textures not yet sampled this
  frame) are independent of each other.
- **Change.** Queue the copies meant for `upload_cmd` and flush them once per frame (before `cmd` is submitted, or at the first scope break): one
  barrier with all `to_dst` image barriers, all copies, one barrier with all `to_read`. Mid-frame uploads (texture already sampled) keep today's path.
- **Picture.** T0 (same copies, same order per image).
- **Measure.** Count barriers per frame in the profile (expect 2 x animated sprites per tick); GPU ms with `--proxy 4k` A/B in a lava / water / fire
  view (`fxfield`).
- **Size.** S.

### I-6 A lean terrain fragment variant (register pressure)
- **Guideline.** Intel: "Aim for 16 or fewer temporaries per shader"; reducing register pressure "not only increases SIMD width" (Xe-LP guide, General
  Shader Guidance); AMD: occupancy follows VGPR count (RDNA guide, Shaders). Uniform branches do not lower the allocation of the path not taken.
- **Code.** `fs_main` / `fs_solid` call `atlas_color_g` (`terrain.wgsl:320-415`: the tap loop, tile clamp, by-alpha weighting) and `glowed` (`:424`) under
  uniform branches; with the defaults (mipmaps 0, AF off, Shine off) only `textureSampleLevel(.., 0.0)` runs.
- **Change.** Build-time variants in `build.rs` (naga has no SPIR-V specialisation constants for WGSL `override`s in this flow): `fs_main_plain` /
  `fs_solid_plain` with the mip / AF / glow branches removed, picked when `misc.w == 0 && dyn_count.y == 0`. The kept operations keep their order and
  `NoContraction`.
- **Picture.** T0 (the removed code never ran with those settings; the screens harness and `MC_GFX_DIFF` prove it).
- **Measure.** First RGA: VGPRs / occupancy of `fs_main` vs the plain variant for `gfx90c` and `gfx1035`; do the slice only if the count drops a tier.
  Then `--proxy 4k` `g_terrain`.
- **Size.** M.

### I-7 MSAA: store and resolve once (only when MSAA is on)
- **Guideline.** Intel: minimise per-sample work; consider TAA / CMAA instead (Xe-LP guide, Anti-Aliasing). "Use 4x MSAA or less" (RDNA guide).
  Store what is needed, `DONT_CARE` the rest (Khronos TBR guide).
- **Code.** `begin_rendering_ops` (`emu/rec.rs:209-233`) gives the multisampled colour `STORE` plus an `AVERAGE` resolve into the frame on every scope, and
  multisampled depth `STORE`. Every scope break inside the world (texture uploads, the occlusion resolve, read-backs) resolves the full frame again.
- **Change.** Resolve only on the scope that `world_end` closes (open scopes without `resolve_image_view` and reopen the last one with it, or a single
  `vkCmdResolveImage` at `world_end`, whichever the iGPU capture prefers), and count `pass_breaks` inside the MSAA bracket.
- **Picture.** T0 (the resolve of the final contents is the same).
- **Measure.** `--proxy 4k` with `antialiasing=msaa4`, GPU ms A/B; `pass_breaks` per frame.
- **Size.** M. Low priority: MSAA defaults off.

### I-8 16-bit terrain indices
- **Guideline.** Smaller vertex-fetch data and fewer attributes help vertex-bound GPUs (Xe-LP guide, Geometry Transformation: "eight attributes per
  clock"; RDNA guide, Resources).
- **Code.** `cmd_bind_index_buffer(.., UINT32)` (`terrain/renderer.rs:2919`, `:2936`) over a shared `0 1 2 2 3 0 + 4k` pattern sized to the largest section
  (`:2131-2134`, `:2234`); draws carry `vertex_offset` (`terrain/draw.rs:29-98`).
- **Change.** UINT16 pattern of 16 384 quads; the CPU emitters and the cull shaders split a run at 16 384 quads (a section can hold more).
- **Picture.** T0 (same triangles, same order).
- **Measure.** `gpu_gate.py` RD 32 (vertex-bound), `g_terrain` A/B, RTX proxy valid.
- **Size.** S-M. Gain small; do after I-1 / I-2.

### I-9 Discard-free emulator variant for draws without the alpha test
- **Guideline.** As I-1.
- **Code.** `fs_main` / `fs_inst_b` (`emu.wgsl:343-389`, `parts/emu_bindless.wgsl:35`) always contain `finish`'s `discard`; vanilla turns GL_ALPHA_TEST off for
  some opaque draws (the hand's item, block outline, sky, held maps).
- **Change.** A second pipeline / entry point without the alpha-test block, picked when the alpha function is off (`af == 0`, flags bits 3-5).
- **Picture.** T0.
- **Measure.** Count draws with `af == 0` per frame first (profile); only if they cover many pixels.
- **Size.** S-M. Probably small.

## 3. Already in line with the guides (no change)
- One primary command buffer pair (`upload_cmd`, `cmd`) and **one `vkQueueSubmit` per frame**, `ONE_TIME_SUBMIT` (`frame.rs:1029`, `:969` / `:1185`).
- No ALL_COMMANDS / ALL_GRAPHICS barriers in the game's frame (only in `particles/replay.rs`, `lod/replay.rs` test tools and the Studio host).
  Upload -> draw barriers name exact stages (`renderer.rs:2265-2276`).
- Depth: `D32_SFLOAT`, depth-only, reverse-Z cleared to 0 (a fast-clear value) - what AMD and Intel recommend; do not move to D24 or D16.
- Full-screen passes draw one triangle (`post/*.rs`, `world_target.rs`).
- Terrain: 16-byte palette vertices on by default, near-to-far order, sky after terrain, GPU culling, `textureSampleLevel` (Intel's fast `sample_l`) on
  the default path; `textureSampleGrad` (`sample_d`, quarter rate on Intel) only with mips on and no tile clamp.
- Emulator: 48-byte push constants per draw, a dynamic-offset UBO for the rest, samplers reused by key; bindless only for entity batches
  (`PARTIALLY_BOUND | UPDATE_AFTER_BIND`, 256 images: far below Intel's 1M descriptor limit).
- Present: FIFO for vsync, MAILBOX / IMMEDIATE otherwise; min + 1 images (3 for MAILBOX); 2 frames in flight. Read-backs use `GpuToCpu` (cached).
- Device choice prefers a discrete GPU, then the integrated one (`instance.rs:85`): a laptop with both uses the dGPU.

## 4. Not proposed (and why)
- **FP16 arithmetic** in the fragment shaders (Intel / AMD double-rate fp16;
  [Khronos 16-bit sample](https://docs.vulkan.org/samples/latest/samples/performance/16bit_arithmetic/README.html)): changes rounding of the colour
  products (T2 at best), needs `shaderFloat16` + naga's `enable f16`. Revisit only if RGA shows the terrain shader VGPR-bound after I-6.
- **BC-compressed atlas**: the atlas is rewritten every tick (animations) and BC changes texels (T2, look).
- **FIFO_RELAXED** (AMD's vsync-on advice): tears on a late frame, a visible change; the user's vsync choice stays FIFO.
- **Hardware anisotropic filtering** instead of the shader's tap loop: the loop exists because hardware AF bleeds neighbouring sprites (`terrain.wgsl:302-309`).
  AF is off by default; on an iGPU a lower tap cap is a user setting.
- **Timeline semaphores**: per-slot fences already pace two frames; no GPU time to win.
- **Async compute / a transfer queue** for culling or uploads: iGPUs have one engine doing the work; extra queues add sync, no throughput.
- **Render Scale default on iGPU**: the biggest lever (LOWEND-2/4 exist), but it changes the look: the user's call, as before.
- Occlusion-culling scope break (a drain per opaque pass): already GP-4 T-2 (Hi-Z pyramid), gated on GP-0 / P-0 numbers.

## 5. Order
1. P-0 counters (clears, barriers, stamps, `pass_breaks` per frame) if not already landed: they make I-2, I-3, I-5, I-7 measurable on the PC.
2. I-3 and I-5 (S, T0, no look questions).
3. I-2 (S-M, T0).
4. I-1 `auto` default and I-4 (GP-6): user decision + the iGPU capture.
5. I-6 after RGA; I-8, I-9, I-7 last.

## Sources
- Intel, [Xe-LP API Developer and Optimization Guide](https://www.intel.com/content/www/us/en/developer/articles/guide/lp-api-developer-optimization-guide.html)
- AMD GPUOpen, [RDNA Performance Guide](https://gpuopen.com/performance/); [Using Vulkan Device Memory](https://gpuopen.com/learn/vulkan-device-memory/)
- [VMA usage patterns](https://gpuopen-librariesandsdks.github.io/VulkanMemoryAllocator/html/usage_patterns.html);
  A. Sawicki, [Vulkan memory types on PC](https://asawicki.info/news_1740_vulkan_memory_types_on_pc_and_how_to_use_them)
- Khronos, [Tile Based Rendering best practices](https://docs.vulkan.org/guide/latest/tile_based_rendering_best_practices.html);
  [Vulkan-Samples: pipeline barriers](https://docs.vulkan.org/samples/latest/samples/performance/pipeline_barriers/README.html);
  [16-bit arithmetic](https://docs.vulkan.org/samples/latest/samples/performance/16bit_arithmetic/README.html)
- Arm, [Picking the most efficient load/store operations](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/picking-the-most-efficient-load-store-operations)
- Mesa, [anv: emit timestamp & availability using the same part of CS](https://lists.freedesktop.org/archives/mesa-commit/2022-March/130759.html)
- Traverse Research, [gpu-allocator `vulkan/mod.rs`](https://github.com/Traverse-Research/gpu-allocator/blob/main/src/vulkan/mod.rs)

## 6. Status (2026-11-11, branch worktree-agent-a37d9e0c0780f2212; see docs/decisions/pending/igpu-vulkan-wins.md)
- I-1 built: `vk_solid_split` = auto / on / off, default auto (on for `INTEGRATED_GPU`). RTX at 3840x2160 (GPU-bound stand-in): on = -1.07 ms of 2.73 ms frame GPU time at RD16 (steady rounds), -1.17 of 2.97 at RD24; at 1080p on = +0.03 / +0.09 ms (slower, as SOD-10 found). First run of a fresh game dir was 0.1 ms slower at 4K (unexplained, probably the remesh after the live option change). So early-Z helps exactly when pixel-bound: strong sign for default-on for pixel-bound GPUs; the user decides.
- I-2 built (first whole-target glClear folded into the scope's CLEAR load ops; the two mid-frame depth clears untouched): 4K proxy, RD16: frame GPU 2.80 -> 2.73 ms (3 rounds), pixel-identical on 9 screens scenes (GUI, hand, animated blocks, MSAA, Render Scale, FXAA, solid split).
- I-3 built (iGPU only: one frame in 16 writes the per-pass stamps; `MC_GPU_SAMPLE=n` forces it on any device): stamps per frame 15.9 -> 1.04 on the bench world (up to 512 in crowds); no GPU change on the RTX (expected).
- I-5 built (texture uploads for `upload_cmd` recorded together, one barrier pair per frame).
