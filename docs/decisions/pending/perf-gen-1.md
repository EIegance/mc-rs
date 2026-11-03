# D-pending: PERF-GEN-1 - steady-state frame: the sprite catch-up scan and the frame-log reads

User 2026-11-03: weak-iGPU goal reached, now general improvements. Scope: the standing / looking-round frame in loaded terrain (no streaming).

**Profile** (RTX 4060 Ti, 1280x720, Vulkan modern tier, shipped features; `tools/scripts/gen_bench.py`: perf_bench worlds of the screens scenes, 400
spin ticks after the warm-up, medians of the steady frames; main-thread sampling profile = `MC_PROFILE`, client feature `perf-probe`). The frame is
CPU bound at 0.3-0.5 ms (RD 12-16) and 1.1-1.8 ms (RD 32); the GPU is 0.05-0.5 ms. Share of the main thread before: `render_pass` 28 % (RD 16) /
59 % (RD 32), of which `bring_sprites_up_to_date` 11 % / 25 %, the per-slot `MeshQueue::is_visible` of the pass loop 10 % / 13 %;
`cull_chunks` 10-16 %; `terrain_frame_figures` (a lock on the terrain's statistics that the render thread also takes) 3 % / 6 %;
`render_entities` 11 % in the village (real work). Crowds (occl_open, 500 mobs): entities 0.78 ms of 0.95 ms main, `render_entity` itself.

**Cuts** (identical images, identical behaviour; default on, no setting: they only change how an unchanged answer is found).
1. Sprite catch-up (SOD-8 lazy animation). A sprite no section shows (lava, fire, portal) stays "behind" for good, so the first pass of every
   frame scanned every slot of the window (67 600 at RD 32), a flag lookup for each that has a list. Only `mask & behind` is used, so it now goes over an
   index of the slots with a list and animated sprites (`AnimSlots`, kept by `refresh_slot`) and asks the flag of those that sample a lagging sprite.
2. `MC_FRAME_LOG`-only reads (`take_emu_stats`, `terrain_frame_figures`, `translucent_totals`) run only with the log on (`frame_log::enabled`).
   The bench itself runs with the log on, so the table does not include this gain (a few per cent at RD 32 in the profile).
Tests: `render_world::tests::the_first_pass_brings_the_sprites_of_the_visible_sections_up_to_date` extended (visibility asked only for the section
that samples the lagging sprite; a section losing its lists leaves the index; a refresh adds once; a rebuilt window rebuilds it).
Look gate: Vulkan PNGs of plains, forest, sg_village, sg_mountain, sg_cave, ents_nether, anim_mix, anim_blocks7, anim_hd64_away before / after: byte identical.

**Before / after** (same session, interleaved runs, one round per cell; the cells forest 16, plains 16, cave 12 were run twice because the first
run was disturbed; the render-thread CPU includes its spins, GPU = `MC_GPU_TIMER` frame):

| scene | RD | frame ms (fps) before | after | main-thread CPU ms before / after | render-thread CPU ms before / after | GPU ms before / after |
|---|---|---|---|---|---|---|
| plains | 12 | 0.426 (2347) | 0.344 (2907, -19 %) | 0.389 / 0.319 | 0.309 / 0.311 | 0.122 / 0.122 |
| plains | 16 | 0.509 (1965) | 0.422 (2370, -17 %) | 0.494 / 0.400 | 0.367 / 0.366 | 0.167 / 0.166 |
| plains | 32 | 1.774 (564) | 1.383 (723, -22 %) | 1.569 / 1.179 | 0.771 / 0.796 | 0.487 / 0.510 |
| forest | 12 | 0.447 (2237) | 0.314 (3185, -30 %) | 0.380 / 0.281 | 0.285 / 0.273 | 0.150 / 0.148 |
| forest | 16 | 0.556 (1799) | 0.405 (2469, -27 %) | 0.510 / 0.372 | 0.355 / 0.340 | 0.206 / 0.208 |
| forest | 32 | 1.598 (626) | 1.048 (954, -34 %) | 1.564 / 1.039 | 0.785 / 0.685 | 0.538 / 0.504 |
| village | 12 | 0.412 (2427) | 0.332 (3012, -19 %) | 0.393 / 0.308 | 0.331 / 0.295 | 0.111 / 0.111 |
| village | 16 | 0.532 (1880) | 0.449 (2227, -16 %) | 0.507 / 0.421 | 0.375 / 0.374 | 0.161 / 0.160 |
| village | 32 | 1.808 (553) | 1.327 (754, -27 %) | 1.569 / 1.116 | 0.819 / 0.791 | 0.489 / 0.458 |
| mountain | 12 | 0.544 (1838) | 0.392 (2551, -28 %) | 0.412 / 0.325 | 0.314 / 0.271 | 0.141 / 0.136 |
| mountain | 16 | 0.628 (1592) | 0.516 (1938, -18 %) | 0.551 / 0.427 | 0.335 / 0.320 | 0.149 / 0.150 |
| mountain | 32 | 2.026 (494) | 1.423 (703, -30 %) | 1.765 / 1.186 | 0.937 / 0.833 | 0.357 / 0.332 |
| cave | 12 | 0.309 (3236) | 0.259 (3861, -16 %) | 0.294 / 0.243 | 0.252 / 0.228 | 0.052 / 0.052 |
| cave | 16 | 0.463 (2160) | 0.379 (2639, -18 %) | 0.439 / 0.353 | 0.279 / 0.278 | 0.054 / 0.052 |
| cave | 32 | 1.585 (631) | 1.092 (916, -31 %) | 1.507 / 1.045 | 0.527 / 0.481 | 0.056 / 0.055 |

Not measured: a Nether terrain run (no nether world to copy; only the ents_nether scene below) and a walking run (streaming is the other agent's).

Crowd scenes (screens scenes at 1280x720, Vulkan, 3 runs): occl_open 1.043 / 1.078 ms frame, n1_mobs 0.646 / 0.654, ents_items 0.309 / 0.309,
ents_nether 0.259 / 0.255 (before / after): no change, as expected (no animated terrain sprites involved).

**Tried and not shipped.** A per-pass column memo for the opaque pass's `is_visible` (a mask per column in an 8192-entry table): slower
(plains RD 32 main 1.10 -> 1.20 ms), reverted. The remaining `is_visible` cost is cache misses (slot + column flags, nearest-first order).

**Next, if wanted.** (1) The opaque pass loop is 33 % of the main thread at RD 32 (is_visible 21 %, slot reads 7 %): a dense visible bitmap kept in step with
`cull` (change events per column) or a column-ordered walk merged by rank would remove most of it. (2) `cull_classified` 10-14 %: per-column
hash entry plus a 16-row loop. (3) Entities in crowds: 1.5 us per mob on the main thread. The old frame-log spans (fog, sky env, cull parts) were
removed again: `QueryThreadCycleTime` costs more than the code they time.
