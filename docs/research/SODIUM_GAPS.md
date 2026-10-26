# What makes Sodium effective, and what is left for us (SOD-14+ gaps)

Architect, 2026-10-23. A bounded research and profiling pass (about 2 hours) on main `608286c6` (SOD-0..4, SOD-6 + 6b, SOD-8, SOD-12
landed; SOD-5 landing; LOWEND-1 leaf culling landed). Target: players on **weak integrated GPUs** (Intel UHD / Iris, older AMD APUs), so
GPU ms, draws and bytes count as much as CPU ms. Companion: `docs/research/SODIUM_PLAN.md` (the technique catalogue, sections 2-4).
SOD-14 is already taken there (GL `KHR_no_error`), so the new slices start at **SOD-15**.

## 1. Summary

- **The GPU frame on Vulkan is terrain fragment work.** At 3840 x 2160 (the weak-GPU stand-in) the opaque terrain pass is 87 % of the GPU
  frame in a forest and 63 % in a cave. Sky, clouds and rain are fixed full-screen costs behind it. Sodium's answer is early-Z:
  - opaque draws front to back (`SortedRenderLists`);
  - solid quads without `discard` (its terrain materials with per-quad alpha-cutoff bits).

  Both have exact forms here (SOD-15, SOD-10).
- **The CPU frame in mob scenes is the GL emulator.**
  - Entities make 17 600-39 000 emulated GL calls per frame. The emulator's render thread then needs 1.5-4.4 ms, and the frame waits for
    it: `occl_open` runs at 4.7 ms wall, with the render thread at 4.4 ms.
  - Entities that C1 already proved hidden still cost the full call stream: `occl_caves` makes 17 601 calls for 6 draws.
  - Sodium's immediate model renderer (cuboids written straight to a vertex buffer with CPU matrices) and Entity Culling (hidden
    entities skipped) are the models. Our exact forms are SOD-17 (dry entities bypass the emulator) and SOD-18 (native model walk).
- **Weak GPUs pay per draw.** `occl_open` issues 3 211 entity draws per frame, `n1_mobs` 1 199. The batched, indirect path exists and is
  exact, but it is off (`MC_EMU_ENTITY_INDIRECT`). Turning it on (SOD-16) takes the call count to about 100 per frame. This is Sodium's and
  ImmediatelyFast's multidraw idea.
- **The GL renderer is the wrong choice on an iGPU.** The same forest costs 8.7 ms of GPU on GL against 1.7 ms on Vulkan at 4K.
  Entities cost 2.5-2.8 ms of GPU on GL against 0.12 ms on Vulkan: GL's display lists are bound by the draw count. GL must keep vanilla's
  call trace, so the lever there is the renderer choice (a launcher hint, section 4, item 10), not a slice.
- **Already at or past Sodium** (no gap left worth a slice):
  - region arenas, multidraw and GPU culling (VK9-VK11);
  - the section graph (SOD-6b);
  - the mesher (SOD-1..4, SOD-12);
  - lazy animation uploads (SOD-8);
  - particles (VK12: 33 µs GPU at 4K in `part_storm`);
  - GUI and text batching (N2);
  - the lightmap (X2).

## 2. Method

- **Build.** Release `client --features perf-layer,vulkan` from this branch, with a new harness (opt-in, nothing drawn differently):
  `MC_GPU_PASS=1` writes a GPU timestamp at every frame-log lap. GL uses `glQueryCounter(GL_TIMESTAMP)` (`crates/client/src/gpu_marks.rs`).
  Vulkan uses `vkCmdWriteTimestamp` queued in the emulator's stream (`crates/render-vk/src/emu/marks.rs`). The frame log then has
  `#g_<lap>` columns, in µs of GPU time that ends at that lap: `#g_l_terrain` is the opaque terrain pass, `#g_l_water` the translucent
  passes, `#g_l_weather` rain and snow.
- **Runs.** Each run is a screens scene drawn through the normal frame path, offscreen (`MC_SCENE_FBO=1`) at 1280 x 720 and 3840 x 2160:
  - `--scene` with `--screenshot` and `--frames 900`;
  - fps unlimited;
  - `MC_FRAME_LOG`, `MC_GPU_TIMER`, `MC_GPU_PASS`, `MC_EMU_PROFILE=200`.

  Means are taken over the frames after the terrain appears (+100); there are 10 k-40 k frames per run. The runner is a scratch script,
  `scene_prof.py`: it copies the scene's golden world the way `screens.py` does.
- **Hardware.** PC, Ryzen 9 5950X, RTX 4060 Ti; there is no integrated adapter (`Win32_VideoController` lists only the NVIDIA card).
  Weak-GPU stand-in: 4K is 4 x the pixels of 1080p. An Intel UHD 620 has about 1/45 of a 4060 Ti's fill rate and ALU, so **iGPU at
  1080p ~ 4060 Ti at 4K x 12** for fill-bound passes. That factor is an estimate; draw-bound costs scale with the draw count instead
  (about 2-5 µs per draw on iGPU drivers, also an estimate).
- **Noise (read before the numbers).**
  - Another agent's client ran during the 720p batch, and **the user's own game** (personal build, started 18:46) ran during the 4K
    batch. One 4K scene rerun (`sg_village`) gave a GPU time of 0.66 ms against 2.98 ms in the batch.
  - So single 4K GPU values carry up to 4x noise. The water values of `sg_village` / `rain` at 4K are marked as noisy below.
  - CPU values (thread cycles) are steady: they agree within about 10 % between the two batches.
  - No further PC runs were made once the user's game was seen. The view 8/12/16 surface fly paths come from the SOD-6b bench
    (`docs/decisions/pending/sod6-section-graph.md`), not from new runs.
- **Perturbation.** On Vulkan a mark is a native pass, so it flushes the pending entity batch. The entity scenes may show a few more
  batches than without marks.

## 3. Measured (main `608286c6`, release, medians of the per-frame means)

### 3.1 Frame totals (ms per frame)

`cpu` is the main thread's CPU, `rt` the emulator's render thread (`emu_thread`, default on, Vulkan only) and `gpu` is `MC_GPU_TIMER`.
`calls`, `draws` and `binds` come from `MC_EMU_PROFILE` (Vulkan); `drawn` is the terrain sections drawn.

| scene | renderer | 720p cpu / rt / gpu | 4K cpu / rt / gpu | drawn | calls / draws / pipeline binds per frame |
|---|---|---|---|---|---|
| forest | Vulkan | 0.452 / 0.267 / 0.100 | 0.565 / 0.305 / 1.667 | 247 | 473 / 19 / 3 |
| forest | GL | 0.764 / - / 0.319 | 0.886 / - / **8.717** | 510 | - |
| view_water (ocean) | Vulkan | 0.371 / 0.256 / 0.046 | 0.456 / 0.230 / 0.322 | 109 | 333 / 7 / 3 |
| view_water | GL | 0.620 / - / 0.125 | 0.635 / - / 0.597 | 109 | - |
| occl_caves | Vulkan | 1.381 / **1.524** / 0.048 | 1.502 / 1.559 / 0.287 | 132 | **17 601 / 6** / 2 |
| occl_caves | GL | 1.487 / - / 0.194 | 1.531 / - / 1.821 | 144 | - |
| n1_mobs | Vulkan | 1.910 / **2.367** / 0.083 | 1.867 / 2.293 / 0.367 | 1 | 20 138 / **1 199** / 76 |
| n1_mobs | GL | 1.952 / - / 0.735 | 2.129 / - / 4.004 | 138 | - |
| sg_village | Vulkan | 0.509 / 0.327 / 0.091 | 0.714 / 0.345 / 0.660 (rerun; batch 2.978) | 307 | 455 / 13 / 3 |
| sg_village | GL | 0.816 / - / 0.375 | 0.981 / - / 3.889 | 715 | - |
| part_storm | Vulkan | 0.405 / 0.275 / 0.033 | 0.634 / 0.299 / 0.220 | 126 | 396 / 6 / 2 |
| part_storm | GL | 0.805 / - / 0.141 | 0.849 / - / 0.734 | 126 | - |
| rain | Vulkan | 0.507 / 0.265 / 0.174 | 0.733 / 0.367 / 2.878 (noisy) | 259 | 369 / 7 / 3 |
| rain | GL | 0.830 / - / 0.430 | 1.558 / - / 1.557 | 543 | - |
| occl_open (mob crowd) | Vulkan | 2.002 / **4.370** / 0.070 | 1.815 / 4.119 / 0.347 | 114 | **39 001 / 3 211** / 9 |
| occl_open | GL | 1.976 / - / **2.833** | 1.929 / - / 2.782 | 114 | - |

Wall time per frame is the larger of `cpu` and `rt` in the Vulkan entity scenes: `occl_open` runs at 4.72 ms wall against GL's 5.26 ms.
Bytes uploaded per frame: 0.0 KiB through the emulator in every scene, because a still scene has no chunk uploads and SOD-8 has no
animation to upload. The upload side was measured in SOD-8 (19 KB/frame vanilla) and SOD-0 (terrain bytes per section), and SOD-5 cuts
it a further 30-43 %.

### 3.2 GPU per pass (µs, `#g_<lap>`; the segment that ends at the lap)

| scene / res | sky | clouds | terrain (opaque) | entities | block ent. | translucent | weather | hand / gui |
|---|---|---|---|---|---|---|---|---|
| forest VK 720p | 10 | 12 | **66** | 0 | 0 | 4 | 0 | 0 |
| forest VK 4K | 64 | 93 | **1 457** | 0 | 0 | 10 | 0 | 8 |
| forest GL 4K | 61 | 96 | **8 391** | 1 | 0 | 81 | 0 | 4 |
| occl_caves VK 4K | 63 | 0 | **182** | 0 | 0 | 0 | 0 | 8 |
| occl_caves GL 4K | 60 | 0 | 1 545 | 129 | 3 | 0 | 0 | 6 |
| n1_mobs VK 4K | 64 | 24 | 82 | **144** | 1 | 0 | 0 | 12 |
| n1_mobs GL 4K | 103 | 42 | 1 999 | **1 420** | 41 | 0 | 0 | 8 |
| occl_open VK 4K | 70 | 0 | 111 | **120** | 0 | 0 | 0 | 9 |
| occl_open GL 4K | 63 | 0 | 148 | **2 495** | 0 | 0 | 0 | 4 |
| sg_village VK 4K (rerun) | 67 | 115 | 209 | 0 | 6 | 221 | 0 | 5 |
| rain VK 720p | 9 | 12 | 58 | 0 | 0 | 4 | **81** | 0 |
| rain VK 4K | 65 | 95 | 270 | 0 | 0 | 1 630 (noisy) | **777** | 4 |
| rain GL 4K | 72 | 96 | 555 | 1 | 0 | 20 | **715** | 7 |
| view_water VK 4K | 64 | 0 | 59 | 0 | 0 | 73 | 0 | 91 |
| part_storm VK 4K | 65 | 23 | 64 | 0 | 0 | 0 | 0 | 0 (particles 33) |

### 3.3 Main-thread CPU per lap (ms; Vulkan 720p; GL in brackets where it differs)

| scene | pre | cull | count | clouds | terrain | entities | block ent. | water | weather | swap / wait |
|---|---|---|---|---|---|---|---|---|---|---|
| forest | 0.045 | **0.111** | 0.030 | 0.079 (GL 0.283) | 0.050 | 0.005 | 0.048 | 0.034 | 0.001 | 0.019 |
| occl_caves | 0.051 | 0.124 | 0.031 | 0.081 (0.286) | 0.026 | **0.783** | 0.143 | 0.012 | 0.001 | 0.095 |
| n1_mobs | 0.055 | 0.120 | 0.029 | 0.083 (0.275) | 0.030 | **1.103** | **0.310** | 0.014 | 0.001 | 0.128 |
| occl_open | 0.069 | 0.132 | 0.049 | 0.087 (0.310) | 0.035 | **1.219** | 0.025 | 0.017 | 0.001 | **0.325** |
| rain | 0.046 | 0.103 | 0.027 | 0.077 | 0.048 | 0.005 | 0.026 | 0.036 | 0.087 | 0.021 |

In light scenes the fixed laps take about 0.27 ms of a 0.40-0.50 ms main thread (55-65 %): `pre`, `cull`, `count` and `clouds`. They are
independent of the scene and grow with the view distance. `cull` is vanilla's frustum flag pass over every `RenderChunk`, about 4x the
chunks at view 16 against these view-8 scenes. Surface frames at view 16 / 24 / 32 are CPU-bound on this PC: 1.0 / 2.2 / 3.1 ms wall,
with terrain GPU at 0.40-0.45 ms (SOD-6b bench).

## 4. Ranked gaps

Shares: dev = the dev PC at 720p; weak = 4K x 12 for fill-bound passes (section 2), or the draw count x 2-5 µs for draw-bound ones.
Exact = byte-identical picture (`MC_GFX_DIFF`), default ON allowed; look = an option, default OFF.

| # | cost | share: CPU / GPU, dev -> weak (est.) | Sodium (or companion) technique | exact? | effort | slice |
|---|---|---|---|---|---|---|
| 1 | **Opaque terrain fragments**: overdraw in foliage; layer 0 always has `discard` (alpha test), so early-Z writes are lost | GPU 66 % (forest 720p) / 87 % (forest 4K) / 63 % (cave 4K) -> forest at 1080p on an iGPU ~ 17 ms of ~20 ms | front-to-back region lists (`SortedRenderLists`, `RenderSectionManager`) + solid / cutout materials with per-quad alpha cutoff (`terrain/material`, `DefaultTerrainRenderPasses`) | **exact**: region order is already free in VK11's grouped pass (proven by `MC_GFX_DIFF`); SOD-10's coplanar guard | S (order) + S-M (split) | **SOD-15** (order), **SOD-10** (split, now justified) |
| 2 | **Entity draw count** on the GPU | 1 199-3 211 draws/frame; GPU 35-144 µs on the dev PC -> iGPU draw-bound ~3-15 ms in mob scenes | multidraw / indirect batches (Sodium `MultiDrawBatch`; ImmediatelyFast batching; Nvidium indirect) | **exact** (same commands, same order, one `vkCmdDrawIndexedIndirect` per batch) | S (the path exists: `MC_EMU_ENTITY_INDIRECT`) | **SOD-16** |
| 3 | **Hidden entities still run the GL call stream** (C1 dries the part geometry only) | `occl_caves`: 17 601 calls for 6 draws: main 0.78 ms + render thread 1.52 ms (the frame's limit) | Entity Culling (tr7zw: skips render of entities hidden by async ray casts; heuristic, a frame late) | **exact form**: dry entities run the model code (shared pose side effects) against a client-side state-only sink; only the GL state that outlives the entity reaches the emulator | M | **SOD-17 done** (render thread -43 % in `occl_caves`) |
| 4 | **Visible entity models through the emulator**: matrix calls and list calls per part | `occl_open`: 39 001 calls, render thread 4.37 ms, main `l_entities` 1.22 ms; `n1_mobs` 2.37 / 1.10 ms. Resolution-independent; weak laptop CPUs are 2-3x slower | Sodium immediate `EntityRenderer` (`ModelPart` cuboids prepared once, pose matrix on the CPU, quads written straight into the buffer); ImmediatelyFast | **exact form**: the part tree walks a native `f32` matrix stack with the emulator's own maths (N1b `mstack.rs`) and appends instances; GL only for real state changes | L | **SOD-18 step 1 done** (batched region ops, `occl_open` wall -9.5 %, `n1_mobs` -5 %; the other visible-entity GL calls are left) |
| 5 | **Fixed main-thread laps**: `cull` (vanilla frustum flag pass) + `count` + `pre` | 0.20-0.25 ms of a 0.40-0.50 ms main thread in light scenes (~50 %); ~4x the chunks at view 16 | frustum test per region box before sections (`OcclusionCuller` + `Viewport` / `SimpleFrustum`) | **exact form**: keep every `RenderChunk`'s vanilla flag and its 1/16 re-test, but decide whole 8 x 8 x 16 regions that are entirely in or out with one box test; only boundary regions run the per-chunk `f64` test | S | **SOD-19** |
| 6 | **Clouds rebuilt every frame** | main 0.07-0.09 ms (Vulkan), 0.28-0.31 ms (GL, must stay); GPU 93-115 µs at 4K -> ~1.2 ms on an iGPU | `CloudRenderer`: geometry cached, rebuilt only when the cloud cell or the visible faces change; the scroll as a translation | **exact form**: the scroll in the vertex shader with `NoContraction` and the emulator's `f32` order (VKDIFF did the same for terrain; N5 failed only on FMA) | S | **SOD-20 done** (main clouds lap 0.065 -> 0.002 ms; GPU unchanged: 0.22 ms of the 4K frame is the two blend passes' fill) |
| 7 | **Rain and snow fill** (fancy: 21 x 21 columns, blended, alpha 0.01, no culling) | GPU 47 % of the frame in `rain` at 720p (81 of 174 µs), 0.72-0.78 ms at 4K on both renderers -> ~9 ms on an iGPU | none in Sodium (Sodium Extra: weather toggle; MoreCulling: rain culling) | **look**: vanilla's own Fast radius 5 (121 columns, -73 % quads) under fancy graphics, option default OFF | S | **SOD-21** |
| 8 | **Sky dome full-screen fill** behind opaque terrain | GPU 60-70 µs at 4K in every scene (20-25 % of light scenes) -> ~0.8 ms on an iGPU | none (Sodium only skips the sky under water, a look change) | **exact form, conditional**: draw the sky after the opaque terrain pass with depth range [0, 0] and compare EQUAL against the cleared 0. Only when no pass between them reads the colour (pre-terrain clouds blend over the sky, so not with them); the sky writes no depth (`renderSky` masks it) | M | **SOD-22 done** (`vk_sky_after_opaque`; GPU at 4K -0.04 ms village, -0.06 ms sunset), **SOD-22b done** (also with pre-terrain clouds: their depth, the sky where they wrote, their colour; `docs/decisions/pending/sod-22b.md`) |
| 9 | Translucent passes (fancy water: depth pass + blended pass, CPU-ordered draws) | GPU 73-221 µs at 4K (`view_water`, `sg_village`), CPU water 0.03-0.07 ms | Sodium sorts quads (cannot port); its GPU-side batching | exact: SOD-7 (GPU compaction in vanilla order) | M | SOD-7 (keep) |
| 10 | GL on an iGPU (terrain GPU 5.7x Vulkan's, entities 20x) | forest 4K GPU 8.7 vs 1.7 ms; `occl_open` 2.8 vs 0.35 ms | - (GL keeps vanilla's call trace) | - | S | launcher hint: recommend Vulkan when `vk_info` reports an integrated adapter (user decision; vanilla text by default) |
| 11 | Block entities (chests, signs) | main 0.14-0.31 ms in `occl_caves` / `n1_mobs` (both renderers) | MoreCulling: sign-text / item-frame back culling, block-entity culling; Entity Culling | exact through C1 dry + SOD-9 (graph); MoreCulling's look options default off | S | SOD-9 (keep) |
| 12 | Terrain vertex bandwidth (iGPUs share system RAM) | 28 B/vertex today | `CompactChunkVertex` (20 B, not exact) | exact palette form | M | SOD-5 (landing) |

Not gaps (measured small or already done): particles (VK12; `l_particles` 0.07 ms, GPU 33 µs at 4K), GUI / text (N2), animation (SOD-8),
the lightmap (X2), meshing (SOD-1..4, 12), section occlusion (SOD-6b), and fog (SOD-11 only matters at view 32: re-measure after SOD-15).

## 5. Sodium and its companions: what each technique is, and whether it can be exact here

| project | technique (source area) | exact here? | status |
|---|---|---|---|
| Sodium | chunk renderer: region arenas, shared quad index buffer, multidraw (`render/chunk/region/RenderRegion`, `gpu/arena`, `DefaultChunkRenderer`, `MultiDrawBatch`) | yes | done (VK9-VK11) |
| Sodium | render lists sorted near to far per region (`SortedRenderLists`, `ChunkRenderList`): early-Z | yes (opaque layer, region granularity) | **gap: SOD-15** |
| Sodium | terrain materials: solid without alpha test, cutout with per-quad cutoff (`terrain/material/Material`, `AlphaCutoffParameter`) | exact form (OpaqueMap + coplanar guard) | **gap: SOD-10** |
| Sodium | translucency sorting (GFNI, BSP, topological) | no (would fix vanilla's water look) | never; SOD-7 for the GPU side |
| Sodium | occlusion graph + async culling (`OcclusionCuller`, `VisibilityEncoding`) | exact form | done (SOD-6b) |
| Sodium | immediate model renderer (`render/immediate/model/EntityRenderer`, `ModelCuboid`): prepared cuboid corners, CPU pose maths, direct writes | exact form | partly (N1 instanced parts); **gap: SOD-18** |
| Sodium | particle writers, sprite tracking (`SpriteUtil.markSpriteActive`), lightmap, clouds (`CloudRenderer` cached geometry), fog | yes / exact form | done (clouds: **SOD-20**, cached mesh + shader scroll) |
| ImmediatelyFast | HUD / text / item batching into shared buffers, font atlas, sign text cache, persistent mapped buffers | yes | done (N2, N3, mapped rings); sign text cache is look-neutral but small (N4: 0.15 ms) |
| ImmediatelyFast | entity batching (fewer draw calls per render type) | yes | **gap: SOD-16** (indirect path off) |
| Entity Culling | async ray-cast occlusion of entities and block entities, skip render (and optionally client tick) | no (heuristic, a frame late); exact form = C1 dry + SOD-9 + SOD-17 | **gap: SOD-17** |
| MoreCulling | leaf culling modes, block-entity / item-frame / sign-text / beacon culling, rain culling | leaf "depth" modes are look (LOWEND-1 done); back-face item frames exact | small; SOD-9 |
| Nvidium | mesh / task shaders, raster occlusion of section boxes (representative fragment test), temporal visibility; NVIDIA only | exact form only with the tie-order rule | later: SOD-13 (M2) / M4; not for iGPUs |

## 6. Slice briefs (top 5)

Common rules for every brief:
- Vulkan only; GL untouched (`gltrace.py` `GLTRACE OK`, screens 0.000 %).
- A graphics key in `gfx_options.rs` (`KNOWN_KEYS`, default stated), registered as a `GfxToggle` in `main.rs` (`gfx_toggle_env`) so that
  `MC_GFX_DIFF=<key>:2000:<seed>` and `MC_GFX_BENCH=<key>:200:7` work. Add the launcher key where it is a user option.
- Bench with the `MC_GPU_PASS` harness: `#g_l_terrain` etc. at 1280 x 720 and 3840 x 2160 offscreen (`MC_SCENE_FBO=1`), interleaved,
  with no other game client running (check `tasklist`; `graph_bench.wait_idle`).
- Decision entry `docs/decisions/pending/<slug>.md`, a PERF section, the SODIUM_PLAN row, and `preland.py` OK.

### SOD-15 (S): opaque regions near to far

- **What.** The GPU-built opaque pass (layer 0) and the depth-only pass draw their regions in region-slot order:
  `cull_pass` in `crates/render-vk/src/terrain/renderer.rs` pushes `plan.regions` in `infos` order. Sort `plan.regions` by the camera's
  distance to the region box, nearest first, so early-Z rejects hidden foliage.
  - Inside a region the commands already follow the game's list, which is vanilla's near-to-far `sortedChunks`.
  - The CPU fallback (`draw_pass`, `grouped`) does the same with its groups.
  - The translucent colour pass stays as it is.
- **Why exact.** The grouped pass already reorders sections across regions (VK11 proved the opaque picture does not depend on the region
  order, with `MC_GFX_DIFF` byte-identity). This only changes which free order it uses. A coplanar equal-depth pair split across two
  regions is the one risk, and the diff proves the scenes.
- **Key.** `vk_opaque_front_to_back`, default on once proven.
- **Proof.**
  - `MC_GFX_DIFF=vk_opaque_front_to_back:2000:1` and `:2000:2` on `forest`, `sg_village`, `sg_cave`, `sg_mountain`, `explore`,
    `occl_caves`;
  - the look gate (`screens.py --renderer vulkan`) no worse.
- **Bench.** `#g_l_terrain` in `forest` / `sg_village` / `explore` at 4K. Expected: -10 to -30 % terrain GPU in foliage, more on tile-based
  and Intel GPUs (an estimate). The CPU cost of a sort over at most a few hundred regions is negligible.

  **Done** (`vk_opaque_front_to_back`, default on; `docs/decisions/pending/sod15-opaque-front-to-back.md`): CPU lists 39 999 of 40 000 cameras byte-identical (10 scenes x 2 x 2 000), the GPU path within its own atomic-order noise plus a few 1-3 pixel ties; look gate unchanged; GPU ms of the opaque pass at 1080p / 4K: sg_mountain -34 / -27 %, occl_caves -12 / -13 %, sg_village -15 / -4 %, forest +2 / -8 %, caves and flat scenes 0 (the card is not fill-bound; user game running, noisy).

### SOD-10 (S-M): solid quads without `discard` (re-ranked: measured first)

Already specified in SODIUM_PLAN T11 / section 4. Measured justification: terrain is 63-87 % of the 4K GPU frame.
- **Mesher side.** Bucket layer-0 quads into solid (sprite rect opaque in every animation frame: C1's `OpaqueMap`) and cutout.
  - Keep a section unsplit when a cutout quad precedes a coplanar overlapping solid quad (the grass side overlay case). The guard is a
    mesh-level unit test.
  - Store the split as two ranges per section in `vertex.rs`'s buckets.
- **Draw side.** Solid first (pipeline variant without the alpha test), then cutout, both through the VK11 compute pass. Same region order
  as SOD-15.
- **Proof.** `MC_GFX_DIFF=vk_solid_split` (random cameras, the same worlds as SOD-15) plus the look gate.
- **Bench.** As SOD-15. Expected: a further -10 to -25 % terrain GPU (an estimate); none on CPU.

### SOD-16 (S): entity batches as one indirect draw, default on

- **What.** `EmuOptions::entity_indirect` (`MC_EMU_ENTITY_INDIRECT=1`, `crates/render-vk/src/emu/mod.rs:489`) already turns a bindless
  batch's `vkCmdDrawIndexed` per run into one `vkCmdDrawIndexedIndirect` per arena chunk (`crates/render-vk/src/entities/mod.rs` around
  line 436). It is off, so `n1_mobs` makes 1 199 draws and `occl_open` 3 211, against 89-103 batches per frame.
  - Make it a graphics key, `entity_indirect`: default on with the modern tier (`vk_tier` auto and `Caps::bindless_ready`), off on the
    baseline tier.
  - Check the indirect ring's size per frame slot for 4 000 commands.
- **Why exact.** Indirect commands execute in buffer order with the same parameters (`indirect_command` mirrors the direct call), so the
  same draws are made in the same order.
- **Proof.** `MC_GFX_DIFF=entity_indirect:2000:1` on `n1_mobs`, `occl_open`, `occl_zoo`, `ents_villagers`, `ep_shadows` and the item
  scenes (`ents_items`); the look gate.
- **Bench.**
  - `MC_EMU_PROFILE` draws per frame (expect ~100);
  - `emu_worker_cpu` (the batch recording is 0.29 ms in `occl_open`);
  - GPU `#g_l_entities` at 720p (the draw-bound case).

  Expected: dev PC render thread -0.1 to -0.3 ms; on iGPUs the draw overhead of 1 000-3 000 draws (est. 3-15 ms) mostly gone.

  **Done** (`entity_indirect`, default on; `docs/decisions/pending/sod16-entity-indirect.md`): 12 scenes x 2 000 cameras byte-identical, draws per frame 1 171 -> 95 (n1_mobs), 3 316 -> 108 (occl_open); GPU ms on the dev PC unchanged (not draw-bound).

### SOD-17 (M): hidden entities bypass the emulator (exact Entity Culling)

- **What.** C1 (`crates/client/src/occlusion.rs`, `Query::is_hidden`; the dry hooks in `entity_model.rs` `Part::call_list` /
  `render_force_transform`) dries hidden entities. Their part geometry is dropped, but every GL call of the renderer still goes to the
  emulator: matrix push / pop / translate / rotate / scale, colour, enables, binds. `occl_caves` makes 17 601 calls per frame for 6 draws.
  - While an entity is dry, route its GL calls to a client-side **state-only sink**. Matrix calls go to a scratch stack: the entity's
    renderer is bracketed by push / pop in `RenderManager.renderEntityWithPosYaw`, so check the depth balance.
  - Non-matrix state calls are coalesced: the last value per state wins.
  - At the end of the dry entity, emit only the net state change (if any) and the net matrix (if unbalanced) to the emulator.
  - The model code itself still runs, which keeps vanilla's shared pose side effects that C1 found (bats, the `ModelBase` fields).
  - Shadows, name tags, leads and held items that C1 keeps drawn stay drawn.
- **Hook.** The `render_gl` dispatch layer: a thread-local "dry sink" flag checked in the generated forwarders, like `emu_tag`. Vulkan
  only; on GL the dry path keeps today's calls (trace).
- **Key.** `vk_dry_entities_sink`, default on once proven.
- **Proof.**
  - `MC_OCC_DIFF` random cameras on `occl_caves`, `occl_zoo`, `occl_window`, `occl_names`, `occl_shadow`, `n1_zoo2` (byte-identical
    frames with the key on and off);
  - a unit test that the net state the sink emits equals the state the full call stream leaves (random call sequences).
- **Bench.** `occl_caves`: render thread 1.52 ms -> expected ~0.3 ms; main `l_entities` 0.78 -> ~0.4 ms (the model code stays).

  **Done** (`vk_dry_entities_sink`, default on; `docs/decisions/pending/sod17-dry-sink.md`; `render-vk/src/emu/dry.rs`). Not in the render_gl forwarders as drafted but inside the emulator's
  `GlApi` (the one place that knows what each call does): `entity_model::with_dry` opens `Emu::dry_begin`; the calls of a list (capabilities, colour, normal, texture coordinates, blend / depth /
  mask / cull / alpha / shade, `glBindTexture`, `glActiveTexture`, the modelview commands) are collected on the game thread (last value wins per slot, per texture unit as the run names it; a
  push / pop pair and everything between vanish) and ONE encoded command reaches the queue when the entity ends or a call outside the list needs the state. `occl_caves` (PC, RTX 4060 Ti,
  1280x720, 11 interleaved rounds, the user's game running): calls to the emulator 17 976 -> 839 a frame (346 runs took 16 506 calls and ran 2 182 commands), render thread 0.338 -> 0.193 ms, wall
  0.994 -> 0.942 ms, main entities span 0.563 -> 0.543 (equal: recording a call costs about what queueing it did, the model code and the occlusion test stay). 15 scenes x 1 500-2 000 random cameras
  byte-identical, also with every judgeable entity forced dry (`MC_OCC_FORCE_DRY=1`), baseline tier, `emu_thread` off; GL traces of the GL renderer equal to the merge-base's; unit tests of random
  streams against the full call stream (state and epoch); 29 of 30 mutants killed, the other is equivalent.

### SOD-18 (L): native model walk for visible entities (exact Sodium `EntityRenderer`)

- **What.** A visible model part today emits GL calls the emulator replays: `glPushMatrix`, `glTranslatef`, `glRotatef`, `glScalef`,
  `glCallList` (instanced through N1), `glPopMatrix`. Replace that GL path per part with a direct walk.
  - `Part::render` / `render_with_rotation` / `post_render` in `crates/client/src/entity_model.rs` apply the same `f32` operations to a
    native matrix stack. Use N1b's `mstack.rs`, whose maths are the emulator's own (`emu/matrix.rs`), so the bits are equal.
  - Then append the instance record (3x4 transform, lightmap, overlay, texture index) directly to the entity batch: the same record
    `entities/instance.rs` makes today.
  - Only real state changes (blend, depth, texture matrix, colour that the shader reads) remain emulator calls, and they end the batch as
    today.
- **Steps.**
  1. A profile of which calls make up the 39 001 per frame in `occl_open` (`MC_EMU_PROFILE` per call kind; a new counter).
  2. The matrix calls of `Part` through the native stack, behind a key.
  3. Remove the per-part list replay.
- **Key.** `vk_native_model_walk`, default on once proven.
- **Proof.**
  - `MC_GFX_DIFF` on every entity scene (`n1_*`, `occl_*`, `ents_*`, `ep_*`, armour, glint, item frames, the hand);
  - the look gate;
  - a unit test of the matrix chain: native vs emulator, bit-equal over random poses.
- **Bench.** `occl_open` render thread 4.37 ms -> expected 1.5-2 ms, wall 4.7 -> ~2.5 ms; `n1_mobs` 2.37 -> ~1.2 ms (estimates).

  **Step 1 done** (`vk_native_model_walk`, default on; `docs/decisions/pending/sod18-model-walk.md`; `render-vk/src/entities/walk.rs`). The draft's premise was out of date: N1b already made the part
  matrices a native stack and N1 the parts instances (no GL list replay is left, 2 list commands a frame); with `emu_thread` the region ops (25 166 of the 39 001 calls in `occl_open`) were
  queued one by one. They now wait in a buffer of the game thread and are ONE command for the worker (regions inside a region are left out, the worker only counts them). Measured per call
  site with the new `MC_EMU_PROFILE` site table (`profile.rs`). Left: the 14 000 other GL calls a frame of the visible entities (colour, enable / disable, active texture ...).

## 7. Next steps outside the top 5

- **SOD-19 (S), done (`region_cull`, default on).** Region-level frustum shortcut for vanilla's chunk flags in `cull`, with the per-chunk `f64` test at boundaries. Identity:
  the flag array and the F3 counters are equal every frame, compared with a brute force over random cameras.
  Result: `cull` span 0.039 -> 0.033 ms (view 8), 0.119 -> 0.086 (16), 0.726 -> 0.323 (32) on the surface; cave 0.163 -> 0.093 (16), 0.761 -> 0.358 (32); 511M sections compared live, 0 differences; screens 0.000 %.
- **SOD-20 (S), done.** Cached fancy cloud mesh with an exact shader scroll, Vulkan (`vk_cached_clouds`; no product in the shader, so nothing to fuse).
- **SOD-21 (S, look, default off).** `rain_radius = fancy | fast`.
- **SOD-22 (M), done (`vk_sky_after_opaque`, default on).** Sky after the opaque pass with the viewport depth range [0, 0] and `GL_EQUAL`, when no pre-terrain clouds are drawn and the terrain is native. Identity: `tools/scripts/sky_late_diff.py` 0 differing frames (sunset, day, night, rain, fast, above the clouds, End, under water). GPU (whole frame, 5 interleaved rounds, clouds off): 4K village 0.290 -> 0.253 ms, 4K sunset 0.347 -> 0.285 ms; 1080p 0.103 -> 0.099 / 0.113 -> 0.096 ms.
- **SOD-22b (S), done (same row).** Also with the clouds drawn before the terrain (the default at ground level): their depth, the sky on the pixels they wrote (`GL_NOTEQUAL` against 0, flat range), their colour, the terrain, the rest of the sky (`GL_EQUAL`); proof in `docs/decisions/pending/sod-22b.md`. Identity: `sky_late_diff.py` 18/18 variants, 300 cameras each, 0 differing (clouds fancy/fast with day, sunset, night, rain). GPU, clouds on, whole frame, 5 interleaved rounds: 4K village 0.406 -> 0.383 ms, 4K sunset 0.472 -> 0.438 ms; 1080p 0.133 -> 0.128 / 0.149 -> 0.137 ms.
- **Launcher hint (item 10).** For the user to decide.
- **Re-measure.** Run this pass again on an idle PC (no other client), and on a real iGPU if the user or a friend has one: the x12 factor
  is an estimate.
