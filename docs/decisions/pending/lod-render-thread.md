# LOD render-thread analysis (lod256, 2026-11-13, read-only, Opus)

Question: the stress baseline (`docs/perf/stress-baseline.json`, dbe0dc50f) has lod256 at 260 fps, main 0.8 ms, "render" 3.5 ms, GPU 3.0 ms
(flyover32 without LOD: render 0.8 ms). Where do the render thread's 3.5 ms go in the LOD path?

## 1. Finding: the 3.5 ms is mostly the fence wait, not LOD CPU work

- `stress.py` reports `#rt_frame_us` as the render thread's busy time (lines 173, 183). It is not. `#rt_frame_us` is the **`frame` tag only**
  (`main.rs` 3341, `render_vk::emu::rt_stats` NAMES index 7). That bucket is the renderer's begin/end commands, **with the fence wait, acquire, submit
  and present inside it** (`rt_stats.rs` 8-9; `emu/mod.rs` 914-940 marks `Frame` around `begin_frame_detached`, and `frame.rs` 853 is the
  `vkWaitForFences` of the slot). The LOD pass itself is recorded inside `native_pass` under the **terrain** tag (`vk_terrain.rs` 150-185), so it
  goes into `#rt_terrain_us`, which the stress suite does not report.
- The numbers fit a GPU-bound frame, with the render thread waiting for the GPU:

| scenario | frame ms (1000/fps) | gpu ms | `rt_frame` ms | frame - rt_frame | bound by |
|---|---|---|---|---|---|
| lod256 | 3.84 | 3.01 | 3.49 | 0.35 | GPU (2 other clients on the GPU) |
| flyover32 | 1.17 | 1.05 | 0.77 | 0.40 | GPU |
| forest16 | 0.98 | 0.94 | 0.79 | 0.19 | GPU |
| mobs420 | 1.62 | 0.50 | 0.19 | 1.43 | main thread (1.53 ms) |

  `rt_frame` follows "frame period minus the rest of the render thread's work" whenever the GPU is the limit, and falls to 0.19 ms when the main
  thread is the limit. In lod256 everything the render thread does apart from the frame tag fits in about **0.35 ms**, and the LOD's share of
  that is small (section 2). The frame is bound by the GPU: 3.0 ms of timestamps plus time-slicing with the 2 other agents' clients
  (`other_clients` 2.0; the rounds were 219 fps / gpu 3.17 and 301 fps / gpu 2.85).
- Not verified by a run: the frame logs of the baseline were deleted after the stats (`stress.py` 458). Section 4 is the run that confirms it.

## 2. Render-thread LOD CPU cost (estimated, steady state at 256 chunks while still filling)

At 256 chunks the cache is still loading during the window: the upload cap is 6 meshes / 1 MiB a tick (`lod_render.rs` 26-28, about
120 sections/s), and 256 chunks means about 20-32 k sections. That takes 3-4 min, but the scenario's warm-up is 60 s. So uploads run on every tick of the window.

| item | where | per frame (260 fps, 13 frames a tick) | notes |
|---|---|---|---|
| `prepare` x2 (opaque, water) | `render-vk/src/lod/mod.rs` 1035-1098, `gpu.rs` 333-428 | 30-50 us | dirty-table flush (few slots a tick), frustum, 2 cull uniforms, ~15 vk commands, 3 dispatches; flat in sections (L4) |
| `record` x2 | `mod.rs` 1100-1185 | 20-40 us | `uniform_bytes_ring` (297-338) rebuilds a 9.4 KB block (8 KB cover mask) with ~2.4 k `extend_from_slice` each pass; <= 16 indirect draws per phase; box raster; scope end/resume for phase 2 |
| section uploads (`in_stream`) | `lod_draw.rs` 62-75 -> `mod.rs` 839-901 | 30-45 us avg, **0.4-0.6 ms on the tick's frame** | `face_layout` scan, `bytes_of` copy (266-273, 2 pushes a quad), then memcpy into the mapped arena, all under the renderer mutex |
| animated tile chains (LK-2) | `mod.rs` 755-778 | < 5 us | a few 1.4-22 KB chains a tick |
| cover mask | `lod_draw.rs` (every 5 ticks) | < 2 us | 8 KB copy |
| **LOD total** | | **~0.1-0.15 ms** | the other ~0.2 ms of the 0.35 is the RD 16 terrain, sky, GUI, submit |

Main thread (not the question, for completeness): the LOD tick costs 113-209 us (`GPU-LOD-PLAN.md` table), including a `view.stats()` walk every tick
(`lod-quick-wins.md` item 6, still open).

### What LK-3 / LK-4 add (built on branches, not in main or in the baseline)

- **LK-3** (foliage: hashed alpha, A2C, leaf fill, hole fill; `f98a880a6`): shader and mesher only. No render-thread CPU. It adds GPU fragment
  work on cut-out pixels, which makes LG-2's split of the parts more valuable.
- **LK-4** (biome tint clipmap; `f8ef54287`): three new costs.
  - Main thread: `TintClip::process` gets up to `WORK_PER_TICK` = 600 k samples a tick ("about a millisecond"). Every 10 ticks a feed
    calls `chunk_biomes` once for each of the 16x16 chunks under the window, and each call allocates a `Vec`.
  - Render thread: `LodRenderer::set_tint_clip` turns every 256-word row into bytes with `flat_map(...).collect()`, one byte at a time, and
    writes each row on its own. One tick can carry up to 260 level-0 rows or ~580 coarse rows, x3 kinds: **0.2-1.8 MB, an estimated 0.5-3 ms on
    one frame**. This happens whenever rows are dirty, which is while sections stream (`set_surface` on every upload) or the camera moves.
  - GPU: a 4.7 MB `CpuToGpu` storage buffer read by every LOD fragment (dependent read). If it lands in system memory, every fragment
    reads it over PCIe (see fix 1).

## 3. Ranked fixes (all lossless: same picture)

The frame is GPU-bound, so the real gain is on the GPU (the LG slices of `GPU-LOD-PLAN.md`, none of them built yet). Render-thread items are cheap,
but they mainly remove hitches.

| # | fix | gain (est.) | effort | risk | files |
|---|---|---|---|---|---|
| 0 | **Measure the right thing**: `stress.py` reports `rt_work` = sum of the 8 busy tags - `#rt_fence_us` - `#rt_acquire_us` - `#rt_present_us`, plus `rt_fence`, `rt_terrain` and `g_lod` (with `MC_GPU_PASS=1`). Rename the current column `rt_frame` | none (avoids optimising the wrong side) | S | none | `tools/scripts/stress.py`, `test_stress.py` |
| 1 | **LG-3 device-local quad arenas** (and the LK-4 clipmap): `GpuOnly` + copy from the frame's `upload_cmd`, or in place on ReBAR. Today the arenas are `CpuToGpu` (`mod.rs` 823). On a card without ReBAR, everything past the 256 MB BAR is system memory, and the vertex stage reads it over PCIe (the 4060 Ti is PCIe 4.0 x8, ~13 GB/s: 5 M quads x 8 B = 40 MB a frame, ~3 ms) | **0 to 2+ ms GPU**, depends on the heap; first check the heap (section 4 step 3) | M | low (deferred frees as today) | `render-vk/src/lod/mod.rs`, `gpu.rs` |
| 2 | **LG-1 pulled indexed quads**: storage-buffer quads, a shared index buffer, 4 vertices a quad instead of 6 instanced vertices (`mod.rs` ~923 `VertexInputRate::INSTANCE`) | 0.3-0.6 ms GPU at 256 chunks (vertex invocations x0.67, better warp packing) | S-M | low (0 differing pixels gate) | `lod.wgsl`, `mod.rs`, `cull.wgsl` (command layout) |
| 3 | **LG-2 opaque-clean pipeline without `discard`** (early-Z for most LOD pixels; LK-3's cut-out on its own pipeline) | 0.2-0.5 ms GPU (more after LK-3) | M | medium (mesher part split, table v2) | `mc-lod/src/mesh.rs`, `lod.wgsl`, `mod.rs`, `cull.rs` |
| 4 | **LK-4 clipmap writes**: write each row (or run of adjacent rows) straight into the mapped buffer as `&[u32]` (one `copy_from_slice`, no byte `Vec`). Merge contiguous rows into one write. Move `process` to a worker | 0.5-3 ms off the frame with each dirty tick (render thread); ~1 ms a tick off the main thread | S | none | `render-vk/src/lod/mod.rs` `set_tint_clip`, `client/src/lod_tint.rs`, `lod_draw.rs` |
| 5 | **Upload copies**: `bytes_of` -> one `copy_from_slice` of the words reinterpreted as bytes (`bytemuck::cast_slice`, LE target); keep the borrowed `face_layout`. Later, the mesh worker writes into a range the render thread reserved, and the render thread only flips the table entry | 0.2-0.4 ms off each tick's frame (render thread); avg 15-30 us | S (copy) / M (worker writes) | none / low | `mod.rs` 266, 839-901; `lod_draw.rs` |
| 6 | **One cull for both layers**: the water pass re-runs the 3-dispatch cull over the same 32 k-slot table. One pass writes both layers' commands, the second `prepare` only binds. The leading all-stage barrier (`gpu.rs` 355-368) also stops frame N's compute from overlapping frame N-1's tail | 0.05-0.15 ms GPU, ~15 us CPU | S-M | low | `gpu.rs`, `cull.rs`, `lod_cull.wgsl` |
| 7 | **LG-5 depth pyramid** in place of the box raster: removes the mid-frame scope break (`scope.end/resume`) and the box draws | 0.1-0.3 ms GPU | M | medium (MSAA / render-scale) | `cull.rs`, `gpu.rs`, `lod_hiz.wgsl` |
| 8 | **Uniform**: write the 8 KB cover mask once when it changes (its own buffer or slot), and only the ~400 B header for each pass | ~10-15 us CPU | S | none | `mod.rs` 297-338, 1123 |
| 9 | **LG-6 GPU node tree** (traversal top-down; cost follows what is visible, not the 32 k slots) | 0.1-0.3 ms GPU at 256 chunks; needed above `MAX_SECTIONS` | L | medium | `cull.rs`, `lod_cull.wgsl`, `lod_render.rs` |

Not worth doing: "GPU-driven culling + indirect draws" and "persistent node draw lists" are already in place (L4: `cull.rs`, one
`vkCmdDrawIndirectCount` per arena, CPU flat in sections; `GPU-LOD-PLAN.md` measured the record at 0.04 ms). Incremental clipmap updates also exist:
LK-4 is row-incremental, and its cost is the byte conversion (fix 4). Moving ingest off the render thread only pays for the memcpy (fix 5).

Order: 0 first (one run tells whether fix 1 is worth 2 ms or nothing), then 4 + 5 (S, hitches), 1, 2, 6, 3, 7, 9.

## 4. Measurement plan (`tools/scripts/stress.py`, scenario lod256)

1. Fix 0 in `stress.py`, then keep the frame logs of this investigation: `frames.unlink` at line 458 should apply only when no `--keep` is given.
   Columns to report: `rt_work`, `rt_fence`, `rt_terrain`, `#rt_uploads_kb`, `g_lod`, `g_terrain`.
2. A clean GPU: run when no other agent's client is open (`other_clients` 0). The baseline row had 2.
   `python -I tools/scripts/stress.py --client --scenarios lod256,flyover32 --rounds 3`, with `MC_GPU_PASS=1` added to the env of `run_round`.
   Expected: `rt_work` 0.3-0.5 ms, `rt_fence` ~2.5-3 ms, `g_lod` ~1.5-2.2 ms. If `rt_work` is above 1 ms, section 1 is wrong. Then split
   `rt_terrain` with `MC_EMU_PROFILE` (`native_ns`).
3. The arena heap: the client log's caps line (`Caps::rebar`, `caps.rs` 484). Without ReBAR, fix 1 is worth the most. LG-3 adds a log line for
   the memory type of each arena.
4. Knob A/Bs on the same exe, one round each, interleaved: `MC_LOD_NO_HIZ=1`, `MC_LOD_NO_FACECULL=1` and `MC_LOD_CPU=1` (on the CPU path,
   `rt_terrain` grows with the sections: that shows the CPU flatness of the GPU path); `gfx lod=off` for the LOD's own GPU and render-thread delta.
5. A fill run (warm 6000 ticks, or `lod_fill` when LG-0 exists) against the current 1200: separates the steady state from the streaming cost
   (`#rt_uploads_kb` > 0 in the window today).
6. LK-4 (when it lands): the same lod256 run, plus a fly path (`fly` > 0) for clipmap churn. Watch `rt_work` p99 and the 1 % low (68 fps
   today).
7. Every fix: `stress.py --compare <rev> --scenarios lod256,flyover32 --rounds 3`; lossless gate as GPU-LOD-PLAN (0 differing pixels in
   `lod_shots` / `tests/lod.rs` replays).
