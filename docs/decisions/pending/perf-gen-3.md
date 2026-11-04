# D-pending: PERF-GEN-3 - walking, Nether, crowds, weather / fire: the visible bitmap and the kept normal matrix

User 2026-11-03: general client perf is the top priority. Scope of this pass: scenes PERF-GEN-1/2 (`perf-gen-1.md`, `perf-gen-2.md`) did not cover. Same tool
(`tools/scripts/gen_bench.py`, RTX 4060 Ti, 1280x720, Vulkan, perf-layer client, `perf-probe` build), now with: `--fly N --speed S` (the camera moves every
frame; 500 ticks at 0.28 blocks/tick = sprinting, chunks stream in), places `nether` (player file in dimension -1, generated on demand), `rain`, `snow`
(level.dat raining) and `fx` (new synthetic world `fxfield` in `tools/screens/build_world.py`: 320 fires on netherrack, torches, 3 nether portals, 15
burn-out torch clocks, powered dust, lava), `--scenes` (crowds / items through `walk_bench.one`), and a render-thread sampling profile
(`MC_PROFILE=dir MC_PROFILE_RT=1 MC_PROFILE_FROM=<bench tick>`, `MC_PROFILE_US`; render-vk `emu::thread::WORKER_START` hook; needs `mc_client.pdb` next to the exe).

**Profile before** (main thread, RD 32 flying / RD 16): the opaque / translucent pass loop 31 % / 21 % of the main thread (`render_pass` self 15 %, `VisTable::get` 11 %,
`is_visible` 5 %: a slot read and a table entry per section with a list, 40 000 a frame, most of them sections out of view); the walking frame has the same
shape as the standing one (main 0.344 vs 0.355 ms at RD 16; the cull never reuses a frame). Crowd (500 mobs): `Query::hidden_box` 16 % of main, entity
models 34 %; render thread 12 % `normal_matrix` (f64 inverse + division + sqrt per part), 8.5 % `region_op` (part matrices), 7 % `memmove`. Fire field: particle
render loop 28 % of main (1 500 particles, 80 ns each, compute-bound). Rain: `render_snow_and_rain` 12 % of main (441 columns, faithful per-column RNG).
Nether: the same pass loop; its `terrain` span is 0.13 ms against 0.075 in plains at RD 16 (not investigated). Not new, not touched: `Sig::of` 2-3 %, `RENDER-AUDIT`'s per-pass `judge_handle` over the
listed ids 15 % of the render thread at RD 32 (`Book::section`, `draw_pass_ids_in_frame`), `audit_frame` 6 % at RD 16.

**Cuts** (identical images, identical behaviour; default on, no setting).
1. Slot bitmap of the visible sections (`render_world::VisBits`, `WorldRenderer::prepare_visibility`, `MeshQueue::visible_mask / visible_log`, `Game::terrain_pass`).
   One bit per window slot (8 KB at RD 32, L1) = `MeshQueue::is_visible` of the slot's section, made from the queue's per-column masks and then kept by a change
   log: `VisTable` bumps an epoch and logs the column whenever a mirrored `hidden` mask changes (also for a column the mirror cannot hold, so the bitmap never goes
   stale), the renderer redoes only those columns (all of them when the log overflowed (1024), the epoch the bitmap was made at is not the log's start, or the
   window's origins / size changed: `walk.epoch`). The pass loop skips a slot with a clear bit before it reads the slot (a cache miss); a pass whose sort just moved
   the slots, or that was not prepared (tests, other callers), asks the closure as before. `MC_LIST_CHECK=1` compares every bit with the closure (ran clean over a
   flight at RD 12 in plains and village).
2. Entity part normal matrix (`render-vk entities::instance::nrm_rows`): the last answer is kept per render thread, keyed by the bits of the 3x3 (parts that are only
   moved share the 3x3 of the part before). A xor-fold compares the key (an array `==` called `memcmp`).
Tests: `render_world::tests::the_visible_bitmap_draws_what_the_closure_draws` (bits vs closure, incremental vs full, unmirrored column, columns outside the window, a
sort between prepare and pass), `mesh_queue::tests::the_visible_mirror_and_the_skips_follow_the_map` (masks = per-section answers, a model kept from the log equals the masks
over 300 frames, the epoch moves only with a changed flag), `entities::instance::tests::the_kept_normal_matrix_is_the_computed_one`.
Look gate (Vulkan PNGs, base vs after, byte identical): plains forest sg_village sg_mountain sg_cave ents_nether perf_rain_snow occl_open n1_mobs anim_mix part_storm
ents_passive ents_hostile ents_villagers ents_items ents_horses ents_wolves ents_players ents_misc ents_riding ents_skulls (`U:/mcwt/agent-aa1e01fe36b142f76-bench/img`).

**Before / after** (interleaved base / after per cell, one round, PC otherwise idle; main = `cpu_total`, render thread CPU incl. spins, busy = `#emu_worker_us`, GPU = `MC_GPU_TIMER`
frame - at RD 32 the GPU number rises when the CPU gets faster (the timer spans the frame's wait), the draws are the same). Flying (500 ticks, sprint speed):

| scene | RD | frame ms (fps) before | after | main CPU ms before / after | render thread CPU ms | render busy ms | GPU ms |
|---|---|---|---|---|---|---|---|
| plains | 12 | 0.339 (2948) | 0.315 (3177, -7 %) | 0.281 / 0.257 | 0.274 / 0.261 | 0.253 / 0.247 | 0.113 / 0.113 |
| plains | 16 | 0.402 (2486) | 0.381 (2623, -5 %) | 0.343 / 0.310 | 0.316 / 0.308 | 0.288 / 0.290 | 0.170 / 0.170 |
| plains | 32 | 1.125 (889) | 0.840 (1191, -25 %) | 0.888 / 0.674 | 0.656 / 0.577 | 0.563 / 0.554 | 0.406 / 0.412 |
| forest | 16 | 0.416 (2404) | 0.386 (2594, -7 %) | 0.353 / 0.315 | 0.338 / 0.321 | 0.314 / 0.307 | 0.183 / 0.184 |
| village | 16 | 0.467 (2140) | 0.453 (2207, -3 %) | 0.380 / 0.348 | 0.332 / 0.318 | 0.363 / 0.372 | 0.260 / 0.264 |
| village | 32 | 1.130 (885) | 0.916 (1091, -19 %) | 0.906 / 0.730 | 0.692 / 0.650 | 0.587 / 0.686 | 0.525 / 0.650 |
| nether | 16 | 0.415 (2410) | 0.388 (2580, -6 %) | 0.353 / 0.328 | 0.249 / 0.255 | 0.201 / 0.207 | 0.067 / 0.069 |

(nether, flying: mean of 3 pairs - generation of new Nether chunks on the server threads makes single runs vary from 0.34 to 0.44 ms.) Standing and looking round:

| scene | RD | frame ms (fps) before | after | main CPU ms before / after | render thread CPU ms | render busy ms | GPU ms |
|---|---|---|---|---|---|---|---|
| plains | 16 | 0.399 (2504) | 0.372 (2687, -7 %) | 0.355 / 0.322 | 0.340 / 0.324 | 0.317 / 0.313 | 0.166 / 0.166 |
| plains | 32 | 1.054 (949) | 0.815 (1227, -23 %) | 0.864 / 0.675 | 0.715 / 0.620 | 0.609 / 0.631 | 0.472 / 0.578 |
| forest | 32 | 0.929 (1077) | 0.783 (1277, -16 %) | 0.807 / 0.645 | 0.685 / 0.590 | 0.594 / 0.657 | 0.515 / 0.645 |
| village | 16 | 0.412 (2427) | 0.404 (2473, -2 %) | 0.361 / 0.348 | 0.345 / 0.345 | 0.316 / 0.321 | 0.160 / 0.162 |
| mountain | 16 | 0.405 (2467) | 0.366 (2735, -10 %) | 0.355 / 0.309 | 0.320 / 0.309 | 0.289 / 0.295 | 0.154 / 0.155 |
| cave | 16 | 0.345 (2900) | 0.303 (3302, -12 %) | 0.307 / 0.261 | 0.261 / 0.242 | 0.223 / 0.225 | 0.052 / 0.052 |
| nether | 16 | 0.357 (2804) | 0.323 (3091, -10 %) | 0.315 / 0.285 | 0.239 / 0.236 | 0.189 / 0.194 | 0.056 / 0.056 |
| rain (plains) | 16 | 0.519 (1928) | 0.464 (2155, -11 %) | 0.463 / 0.411 | 0.410 / 0.386 | 0.324 / 0.328 | 0.220 / 0.223 |
| snow (taiga) | 16 | 0.493 (2028) | 0.475 (2106, -4 %) | 0.419 / 0.386 | 0.303 / 0.306 | 0.403 / 0.433 | 0.349 / 0.370 |
| fx (fire, torches, clocks) | 16 | 0.400 (2502) | 0.396 (2528, -1 %) | 0.366 / 0.359 | 0.243 / 0.244 | 0.191 / 0.190 | 0.078 / 0.078 |

Crowds and item piles (screens scenes, 1280x720, medians of 3 runs x 2 repeats; wall / main / render busy ms): occl_open (500 mobs) 0.990 / 0.904 / 0.966 -> 0.903 / 0.887 / 0.900 (-9 %,
the render thread was the longer side: `normal_matrix` 12 % -> 6 % of it); n1_mobs 0.610 / 0.599 / 0.402 -> 0.620 / 0.613 / 0.416 (noise); ents_villagers 0.216 -> 0.227, ents_items 0.248 -> 0.256,
ents_nether 0.202 -> 0.206, part_storm 0.180 -> 0.170, perf_rain_snow 0.332 -> 0.326 (the first repeat of the small scenes was 3-10 % slower after, the second equal: noise, no change expected).
Weaker CPU: the plains RD 16 standing frame pinned to two physical cores (affinity mask 5): 0.472 -> 0.450 ms (-5 %), main 0.357 -> 0.311 ms (-13 %); the 4 threads of an idle server, the
render thread and the main thread hardly contend in a steady frame.

**Tried / not shipped.** Particle culling by the quad's centre first (the loop is compute-bound, ~80 ns a particle, the exact box test is a small part); a frame memo of
`Query` section masks for the entity occlusion (2 % of main in a crowd); `Sig::of` once per frame (1 %; needs a chunk-map epoch that the many `chunks.insert / remove` sites do not give).

**Left.** (1) The pass loop still reads the slot of every visible section (origin, list handle: a cache miss each, 5 000 a pass at RD 32): `Listed` could hold handle and origin
next to the slot index (touches the async-sort adoption: not done here). (2) RENDER-AUDIT's per-pass `judge_handle` over all listed ids is 15 % of the render thread at RD 32; a rotating
slice would keep the check (every id within a few frames) - a behaviour decision for the user. (3) Crowds: `hidden_box` 16 % and the model part walk 34 % of main per 500 mobs (1.5 us a mob), the
render thread's part matrices (`region_op`) 8 %: flat profile, no single cut. (4) Fire field: the particle loop (`Box<Particle>` in a `VecDeque`, ~80 ns each).

**Found on the way.** `crates/client/src/ext_options.rs` `KEYS` was `[&str; 42]` with 43 entries on main (the spectator_mode / illumination_enchant merge): the client did not compile; set to 43.
