# CLIENT-PLAN-2 - client CPU and weak-iGPU performance, second round (plan, 2026-11-10)

User 2026-11-10 roadmap: "really optimize the server and especially client". This plan proposes only **new** methods. Shipped or measured and
rejected (not proposed again): ROADMAP C1-C5, C7, C8 (`entity_parallel`, default off), C10 (`hud_cache`), C11/T-3 SIMD frustum; GPU-PLAN GP-0
(g_* columns), GP-1 R1, GP-2 BE-1 (replaced by `be_cheap_culling`), CULL-FARM, CULL-ASYNC (proofs on a worker), CULL-FACES; SOD-16/17/18 (indirect
entity batches, dry sink, batched model walk), N1/N1b/N1c, EMU-RT/EMU-RT2 (render thread, no per-frame sync). **Rejected by measurement:** GP-4 T-1
table cull (removed: door flash, 0.02 ms), GP-8 mesh shaders (no-go: target iGPUs lack the extension, terrain is fragment-bound), TERRAIN-CLUSTER-CULL
and indexless vertex pull (<= 0.02 ms / net loss), CULL-GPU same-frame Hi-Z (slower than the box raster), F3 glyph-run entries (HUD-GUI-REST:
~20 us), game-thread GL state shadow (SOD-18: cost main more than it saved), GPU entity occlusion (late), GPU particle simulation (not identical).
Carried over, still the user's call: ROADMAP C6 (proto2 entity batch packet) and C9 (rotating self-check sample).

Rules: Vulkan is the default renderer (GL = vanilla parity only: GL-path calls stay vanilla's); same picture unless an option; behaviour identical;
land only measured wins; no vendor SDKs (`vendor-gpu-features`).

## 1. Where the frame goes now (facts)
- **PC (Ryzen 9 5950X, RTX 4060 Ti):** GPU ~0.5-1.1 ms a frame (GP-8 table). The frame is `max(main, render thread, GPU)`.
- **Entity crowds are render-thread ("emulator thread") bound** (gp3-c8.md, `par_near_N`, 1280x720): frame 0.71 / 1.13 / 1.60 ms at 50 / 150 / 360
  mobs = the render thread's time; main with `entity_parallel` 0.33 / 0.54 / 0.94 ms. So **~2.9 us of render thread per visible mob vs ~2.0 us of
  main**: every main-thread entity win is wasted until the render thread gets cheaper. C8 stays off for that reason.
- What the render thread does per visible mob (PERF-GEN-3, SOD-18 notes, occl_open): ~14 000 un-batched GL state calls a frame (colour 3 900,
  enable / disable 3 700, active texture 1 900 ...: one queue entry + one thunk + one `Inner` state write each), region ops (part matrices:
  `region_op` 8.5 %, `normal_matrix` 12 % -> 6 % after the kept-matrix cache), `memmove` 7 % (queue blocks, `glTexSubImage2D` pixels copied into
  the queue), `Prep` compares at each epoch change, instance writes (128 B a part), then the Vulkan commands.
- **Dynamic texture uploads break the rendering scope.** `map_render.rs` re-uploads ONE shared 128x128 texture for every map drawn, every frame
  (vanilla's `MapItemRenderer`); in the emulator an upload to a texture the frame already sampled ends the scope, copies and resumes (VK6 note) -
  so a map wall of N maps costs N-1 scope breaks (a GPU drain each, worst on iGPUs) and 64 KB of queue copy each.
- Block entities: drawing is cheap (chest 0.31 us, sign 1.2 us, spawner 3.3 us; gp2-be1.md); the proofs that dominated are async now.
- **Weak iGPU (target):** one power budget for CPU and GPU (UMA). Spinning threads (render worker 50 us before sleeping, GL-thread waits 30 us,
  limiter 0.5 ms spin a frame) take package power the iGPU could clock with. Unmeasured: no iGPU record exists yet (D1 below).

## 2. Profile first
**P-0 (S, first slice): name the render thread's time and the iGPU's limit** (diagnostics only, no picture change).
1. Flight columns per render-thread subsystem: `rt_ent`, `rt_be`, `rt_terrain`, `rt_part`, `rt_gui`, `rt_sky`, `rt_frame` (begin / end / acquire /
   submit / present), `rt_other`, `rt_idle` (spins + parks). The game thread already sets `emu_tag` at each `frame_log` span; queue a 1-word tag
   command at those ~12 boundaries and let the worker read the clock there (12 clock reads a frame, always on with the recorder; `MC_EMU_PROFILE`
   stays the heavy per-call tool). Counts: `rt_calls` (queue entries run), `rt_breaks` (rendering-scope breaks), `rt_uploads_kb`, `rt_vkcmds`.
2. `MC_PROFILE_RT=1` sampling (exists, PERF-GEN-3) on the scenes below, top-30 functions of the worker, split "emulation" (`Inner::*`, `c_*`,
   thunks, `region_op`, `Prep`) vs "driver" (`vkCmd*`, `vkQueue*`, inside the ICD). That split decides RT-SPLIT (item 11).
3. A one-command **iGPU capture** `tools/scripts/igpu_capture.py` (user runs it on the iGPU machine; writes one zip): the cross-built client,
   1080p and native res, RD 8 / 12 / 16, plugged in and on battery, scenes below, F3+R flight records with the g_* and rt_* columns, the device
   name / driver, and PresentMon (MIT; Intel's tool, no SDK in the game) CSVs for CPU-busy / GPU-busy per frame and clocks if available.
**Scenes** (all exist unless marked new): `par_near_50/150/360` (entity_par_bench), `occl_open` (500 mobs), `n1_mobs`, `cull_farm` (hidden farm),
gen_bench `plains` / `village` / `mountain` at RD 12 / 16 / 32 standing and `--fly`, `fxfield` (fire), `rain`, and **new Rust-only**
`walls_maps_signs` (48 maps in item frames, 150 signs with text, 30 paintings, 60 chests in one room; built by `tools/screens/build_world.py`).
**Reading a record** (rule for every slice): limiter = the largest of `body - limiter` on main, `rt_busy`, `gpu`. Main-bound -> main items;
render-bound -> section 4; GPU-bound (iGPU) -> g_* columns name the pass (GP-5/GP-6/item 12-13). A slice must name the column it moves.

## 3. Ranked candidates
Gains: ms per frame on the PC unless "iGPU" (est. = estimate; the slice measures it). Effort S < 1 day, M 1-3 days, L a week+.
Proof tier: **T0** byte-identical (queue words / Vulkan commands equal by construction + check mode + `MC_GFX_DIFF` random cameras, 0 differing frames);
**T1** same pixels except accepted coplanar ties (<= a few px, like `vk_gpu_occlusion`); **T2** visually lossless (frame compare with a pixel budget +
side-by-side PNGs, the user decides, default off unless the user turns it on).

| # | item | targets | expected gain | effort | risk | tier |
|---|---|---|---|---|---|---|
| 1 | **P-0** render-thread tags, scope-break counts, sampling split, iGPU capture | all | finds the next 1-2 ms | S | none | n/a |
| 2 | **EMU-WET** visible-entity state sink (SOD-17's net-state run for drawn entities, region ops and draws in order) | render thread, crowds | rt entity time -25..40 % (est.; SOD-17 gave -43 % rt on hidden ones): 360 mobs 1.60 -> ~1.2 ms | M | low | T0 |
| 3 | **MAP-TEX** one texture per map id, uploaded only when the map's colours change (Vulkan) | rt + GPU, bases | N-1 scope breaks + N x 64 KB queue copy -> 0 a frame; est. 10-30 us CPU and a GPU drain per map; large on iGPU | S | low | T0 |
| 4 | **ENT-BAKE** C8 workers produce finished instance records (part matrices, normal rows) from a mirrored entering modelview; the worker checks the mirror and splices | render thread, crowds | rt per mob -30..50 % of what EMU-WET leaves (est.); enables `entity_parallel` on | M-L | low-med | T0 |
| 5 | **SPIN-UMA** park instead of spin on integrated GPUs (render worker, GL-thread waits, limiter tail) | iGPU power budget | iGPU GPU ms -3..10 % in GPU-bound scenes (est.; clocks); 0 on the PC | S | low (pacing) | T0 picture |
| 6 | **MSTACK-SIMD** f32 affine products / normal rows / instance writes with SSE2, same per-element order, no FMA | render thread (and workers) | `region_op` + `normal_matrix` ~15 % of rt in crowds -> ~half | S | low | T0 |
| 7 | **STATIC-REPLAY** recorded queue words per static drawable (sign text, item frame + its item, painting, skull) replayed while its key holds (ImmediatelyFast's sign buffering idea, C10's mechanism) | main, bases | signs 1.2 us -> ~0.2 us each: 150 signs -0.15 ms main; frames / paintings -0.05..0.2 ms | M | low | T0 |
| 8 | **THREAD-BUDGET** core-aware counts and priorities (mesh workers, chunk decode, cull-async, entity_par, the integrated server's threads) on 4c/8t laptops | iGPU laptops | frame-time spikes while streaming; fewer stalls of main / rt | S | low | T0 |
| 9 | **RT-PRESENT** acquire / present / fence wait on a present thread, if `rt_frame` > 0.1 ms on the iGPU record | render thread | 0.1-1 ms on drivers whose present blocks (est.); ~0 on the PC | S-M | med (swapchain rebuild) | T0 |
| 10 | **GP-6** UMA arenas written in place (GPU-PLAN, now measurable on the iGPU machine) | iGPU streaming | -0.2..1 ms on streaming frames (est.) | S-M | low | T0 |
| 11 | **RT-SPLIT** two-stage render thread: emulate (state, batches, instances) -> record (`vkCmd*`, submit) on a second thread, only if P-0 shows driver time > 30 % of rt | render thread | up to the driver share (est. 20-40 % on Intel's Windows driver) | L | med | T0 |
| 12 | **PAR-RECORD** terrain / LOD / particle passes recorded into secondary command buffers on a helper thread (ROADMAP C15) | render thread, RD 24+ | terrain record 0.07-0.2 ms + LOD + particles off the rt | L | med (secondary-buffer cost on iGPU drivers) | T0 |
| 13 | **GP-5** weather column mesh cached, scroll in a vertex stage (GPU-PLAN) | main while raining | -0.1..0.3 ms (`w_weather`; rain = 12 % of main in PERF-GEN-3) | S-M | low | T0 |
| 14 | **C12+** particle slab (ROADMAP C12) and the particle vertex gather on the pool (update stays serial: Random) | main, fire fields | 1 500 particles 80 -> ~30 ns each: -0.08 ms | M | low | T0 |
| 15 | **E-2** entity pose on the GPU (GPU-PLAN GP-3; Flywheel-style instance + vertex-stage composition) | rt + main, crowds | entity CPU -> ~0.2 us a mob (est.) | M | med | T2 |
| 16 | **BE-3 / baked closed chests** (EBE / FastChest idea: static chest geometry in the section mesh, dynamic only while the lid moves) | main + rt, storage rooms | chests already cost 0.09 ms at 300: small | M | med (lighting model differs: entity GL lighting vs terrain shading) | T2 |

Ranking reason: 2-4 and 6 attack the measured bottleneck of entity scenes (the render thread), all T0; 3 is a correctness-of-cost bug that also hits
iGPUs hardest; 5, 8-10 need the iGPU record (P-0) and cost little; 11-12 are large and conditional on P-0; 15-16 are T2 and parked behind the T0 work.

## 4. The emulator-thread bottleneck (entities and block entities)
**Anatomy.** The game thread writes GL-shaped commands (closure entries) into 16 KB blocks; the worker runs them on `Inner` (the GL state machine),
batches model parts into N1 instance batches (`Prep` per epoch change), computes part matrices from region ops (SOD-18), and records / submits
Vulkan. Per visible mob ~2.9 us of worker time; most of it is per-call emulation, not the GPU commands (SOD-16 already cut draws 3 316 -> 108).
**Route, in order (each a T0 slice that keeps the GL renderer untouched):**
1. **EMU-WET (item 2).** SOD-17's net-state collector works on hidden entities only, because a drawn part needs the state at its draw. Extend it:
   inside a judged entity's `with_wet` run, state calls are collected on the game thread as now, and a region op / part draw / anything that reads
   state *flushes the net change* into the same encoded command, followed by the op; the worker applies one encoded run (`Inner::apply_run`) instead
   of hundreds of thunks. Coalescing across mobs (two zombies set the same colour / caps) falls out of "last value wins per slot". Also drop the
   repeated `Normal3b` + `TexCoord2f` per part that SOD-17 noted, when proven dead (a part draw resets them through `Leaves`). Proof: the module's
   random-stream tests (state equal after every op, epoch moves equal) + `MC_GFX_DIFF=vk_wet_sink` 2 000 cameras on the SOD-18 scene list +
   `walls_maps_signs`. Measure: `rt_ent`, `rt_calls`, par_near 50/150/360, occl_open.
2. **MSTACK-SIMD (item 6)** in the same file family (`entities/mstack.rs`, `instance.rs`): each output element keeps its scalar operation order
   (a row x column dot product evaluated left to right; lanes are different elements), no `fma`; the existing `bits(...)` equality tests become
   random-input tests against the scalar functions (kept as reference), as T-3 did.
3. **ENT-BAKE (item 4)** - the byte-identical alternative to E-2. For `entity_par::eligible` mobs the C8 worker already runs the renderer into a
   `SideRec`. Add: the game thread keeps a **matrix-only mirror** (the modelview stack's f32 values computed with `emu::matrix`'s own functions;
   only matrix calls outside regions, ~50 a frame: camera set-up, the entity pass' push / translate) and hands each job its entering modelview.
   The worker runs the region ops with the `mstack` code and writes the finished 128 B instance records + run keys into the recording; the render
   thread compares the entering modelview it really has with the assumed one (16 words) and, if equal, copies the records into the batch
   (`Prep` and batching stay on the render thread: they need the full GL state); if not equal, it replays the region ops as today. Exact by
   construction (same functions, same inputs, verified). Then re-run the C8 bench: if the frame time drops below main, propose `entity_parallel`
   default ON (D2).
4. **Block entities** ride on 1 (chests are N1 parts) and on 7 (signs, skulls, item frames: their text and item streams are static).
5. **Only if 1-3 leave the render thread the limit at 150+ mobs:** E-2 (T2, GPU pose) or RT-SPLIT (if P-0's driver share is high). E-2 also
   unlocks CULL-GPU for entities (shelved note). Not before: E-2 is not byte-equal and changes three pipelines.

## 5. Items in short (what, why exact, how measured)
- **MAP-TEX (S).** Vulkan path only (GL keeps vanilla's per-draw upload): `map_render::render` keeps a texture per map id (LRU, cap 256, freed
  with the world) and a content stamp of `MapData.colors` (bumped where packet 131 writes them); upload only on a stamp change, bind that texture
  in the draw. Same pixels sampled, same draw order -> T0 (check mode: compares the cached texture with a fresh `pixels()` each frame). Also audit
  every in-frame upload with `rt_breaks` (skins arriving, `DynamicTexture`s, the clock / compass item sprites) and fix the same way.
  Measure: `walls_maps_signs`, `rt_breaks`, `g_ent`, rt ms; iGPU record.
- **SPIN-UMA (S).** On `caps.device_type == Integrated` (or `MC_SPIN=0`), the worker and the GL-thread waits park at once (EMU-RT2's condvar path) and
  the limiter's last 0.5 ms uses the waitable timer only. Picture T0; frame pacing measured (flight p99 frame-to-frame jitter) next to the GPU-ms
  gain. The PC keeps the spins (no iGPU there). Decision D3.
- **STATIC-REPLAY (M).** C10's recorder (queue words of a segment) per object, key = every input its renderer reads (sign: 4 lines, edit row,
  font / unicode flag, light at the sign, dynamic-light raise, the selected line blink; item frame: item id / damage / count / NBT hash /
  rotation / map stamp, light; painting: art, light). The words exclude the object's entering matrix ops (they are queued live), so the replayed
  words are the same bytes; check mode re-records and compares. ImmediatelyFast reports 200 signs 70 -> 125 fps on a JVM; ours is cheaper already
  (1.2 us a sign), so the gain is main-thread only and modest - land only if `w_blockent` / `entities` drop measurably in `walls_maps_signs`.
- **THREAD-BUDGET (S).** Read logical / physical cores at start; on <= 8 logical: mesh workers = physical - 2 (min 1), chunk decode and
  cull-async below normal priority, `entity_parallel` off (its guard exists), the integrated server's worker pools capped. Measure on the iGPU
  laptop: `load_hitch_bench.py` max / p99 and the flight `body` p99 while streaming. T0 (thread counts never change results: the mesh queue's
  order is the game's).
- **RT-PRESENT (S-M).** If the iGPU record shows `rt_acquire + rt_present` large: a present thread owns acquire / present; the render worker
  hands it the submitted frame and goes on (one queue, external sync by a mutex). Swapchain rebuilds stay serial. T0.
- **RT-SPLIT (L).** Stage A (emulation) emits a compact Vulkan op list (pipeline / dynamic state / descriptors / push constants / draws, instance
  bytes in mapped memory); stage B records and submits. Same commands in the same order (T0, the command-stream byte compare used by EMU-RT2's
  tests). Only if P-0's split says the driver share is > 30 % (Destiny's "extract / prepare / submit" split is the model).
- **PAR-RECORD (L).** The rendering scope opens with `VK_RENDERING_CONTENTS_SECONDARY_COMMAND_BUFFERS_BIT`; terrain, LOD and particle passes record
  on a helper into secondaries, executed in stream order. Only if `rt_terrain + rt_part` > 25 % of rt at RD 24-32 and the iGPU driver shows no
  secondary-buffer penalty (Khronos multithreaded-recording sample as the reference, Apache-2.0).
- **GP-5, GP-6, C12+:** as GPU-PLAN / ROADMAP; GP-6 now has a machine to measure on.

## 6. Proving "same picture"
- **T0 items** need all three: (a) a check mode that runs the old and new path on the same input and compares bytes (queue words, instance records,
  textures, Vulkan command streams) and panics on a difference; (b) `MC_GFX_DIFF=<key>` random cameras (2 000 on the entity scene list of SOD-18,
  `walls_maps_signs`, `cull_farm`), 0 differing frames; (c) the screens gate unchanged against the original (`land.py --full` before the next build).
- **T1** (none planned): accepted ties named in the decision note, max pixels per frame.
- **T2** (E-2, BE-3 only): frame compare with a pixel budget (count, max channel difference, heat map), side-by-side PNGs at 1080p on the scenes
  above, pans for shimmer; switch default off; the user decides (`graphics-crossroads-screenshots`, `look-preserving-perf`).
- Behaviour: no item touches ticks, packets or Random; the C8 rule holds (anything reading shared mutable state stays serial).
- Gains: interleaved A/B, 5 rounds, medians, on the PC (`perf-bench-high-rd`: RD 12/16/24/32 where terrain matters) **and** one iGPU capture per
  wave; land only with a measured win in the column the item names.

## 7. Slices in order (max 2 working agents; client lane)
1. **P-0** (S, builder) -> ask the user for the first iGPU capture (D1).
2. **MAP-TEX** (S) and **EMU-WET** (M) in parallel (different files: `map_render.rs` vs `emu/dry.rs` + `entity_model.rs`).
3. **MSTACK-SIMD** (S) -> **ENT-BAKE** (M-L) -> re-bench C8, propose `entity_parallel` on (D2).
4. From the iGPU capture: **SPIN-UMA**, **THREAD-BUDGET** (S each, one agent), then **GP-6** / **RT-PRESENT** if their columns are large.
5. **STATIC-REPLAY** (M) if `walls_maps_signs` shows `w_blockent` + hanging entities > 0.3 ms after 2-3.
6. **GP-5**, **C12+** as the records say; **RT-SPLIT** / **PAR-RECORD** only on P-0 evidence; **E-2** last (D4).

## 8. Decisions for the user (recommendation first)
- **D1 iGPU captures:** you run `igpu_capture.py` on the iGPU machine once per wave (~10 min, plugged in + battery; zip to the inbox). Recommended:
  yes - without it items 5, 8-10 are guesses. Alternative: the clock-locked RTX proxy (does not show power sharing or UMA bandwidth).
- **D2 `entity_parallel` default ON** once EMU-WET + ENT-BAKE make the render thread cheaper than main at 150+ mobs on the PC and the iGPU
  laptop shows no loss. Recommended: yes (byte-identical; guard already switches it off on busy machines).
- **D3 SPIN-UMA on integrated GPUs by default.** Recommended: yes, iGPU only (frame pacing may be up to ~0.5 ms less flat there; the PC is unchanged).
- **D4 E-2 GPU entity pose (T2):** build only if the render thread still limits crowds after section 4 steps 1-3. Recommended: wait.
- **D5 MAP-TEX Vulkan only** (GL renderer keeps vanilla's per-draw re-upload, parity path). Recommended: yes.
- Still open from ROADMAP: C6 (proto2 entity batch packet), C9 (rotating self-check sample).

## 9. Outside sources (ideas only; no code copied)
| project | licence | idea taken | here |
|---|---|---|---|
| ImmediatelyFast (RaphiMC) | LGPL-3.0-only | sign text buffering, map atlas, HUD / screen batching | STATIC-REPLAY, MAP-TEX (HUD batching = our C10, done) |
| Flywheel (Engine Room) | MIT (check LICENSE before reading code) | instanced "visuals", change-notified instance handles, async visual updates | ENT-BAKE (exact form), E-2 / BE-3 (T2) |
| Sodium (CaffeineMC) | PolyForm Shield 1.0.0 since 0.6 (older: LGPL-3.0) | compact vertices, multidraw, graph cull, lazy animation (all shipped as SOD-*) | nothing new |
| Embeddium / Nvidium / Iris | LGPL-3.0 | Forge Sodium port; mesh shaders (GP-8 no-go); shader packs | nothing new |
| Enhanced Block Entities / FastChest / Better Block Entities | LGPL-3.0 / various (verify) | block entities as baked chunk geometry | BE-3 / baked chests (T2, parked) |
| ModernFix (LGPL-3.0), FerriteCore (MIT) | - | dynamic resources, deduplicated models / state maps: memory and start-up, not frame time | not in this plan (m1-client-memory) |
| C2ME (MIT) | - | parallel chunk gen / IO: server side; the client's decode is already off-thread (C5, C7) | server plan |
| Destiny renderer (Tatarchuk, GDC 2015); Naughty Dog fibers (Gyrling, GDC 2015) | talks | extract / prepare / submit stages; frame-centric pipelining | RT-SPLIT, ENT-BAKE |
| Khronos Vulkan samples (multithreaded recording) | Apache-2.0 | secondary command buffers per thread | PAR-RECORD |
| PresentMon (Intel) | MIT | per-frame CPU-busy / GPU-busy, measurement only | P-0 iGPU capture |

## User decisions (2026-11-10, questionnaire)
- D1 iGPU capture runs by the user: **No** - work from RTX measurements plus estimates (this also overrides BIOME-ATMOSPHERE decision 8's real iGPU run).
- D2 `entity_parallel` default on once the render-thread items land with a measured frame-time win: **Yes**.
- D3 SPIN-UMA (threads park instead of spinning) on by default on integrated GPUs only: **Yes**.
- D4 E-2 entity pose on the GPU: **plan it now** (visually lossless, behind an option; screenshots for the user). Plan: `E2-GPU-POSE-PLAN.md`.
- D5 MAP-TEX Vulkan only: yes (Vulkan-only rule).
