# lod-fix-b (package B of lod-rootcause-1122: handover, render distance drop, probes)

Not vanilla; all of it is the distant terrain's own bookkeeping (`lod_ring.rs`, `lod_draw.rs`); with `lod` off nothing runs.

## Decisions
1. **Handover tolerance = 1 + the camera's horizontal move in the last tick** (`lod_ring::move_tolerance`, capped at 16 blocks so a teleport is not a speed). The extremes `cam +- tol`
   bound every camera between (the window's edges are monotone in the camera), so the mask's window is inside the window of the next frame at any flight speed (property test, 0.1 to 5 b/tick).
2. **Hold cover (ring off, on a server) is inset by `HOLD_MARGIN` (2 chunks)** and is **none for a window of 33 columns or fewer** (render distance 16 and below): the nodes under the outer
   two chunks stay resident, so the trailing ring of a window step has a node waiting; small windows have no plan cover at all, as single player (report P19-2 residual 2, P19-9). Cost: on a
   server at render distance <= 16 the distant terrain is now resident under all real chunks (hidden by depth and the mask), like single player. Bench numbers to follow from the PC.
3. **A lower render distance waits** (P19-9): the game keeps the real window until the distant terrain draws every meshed column the smaller window gives up (`LodDraw::drop_covered`, the
   ring's `column_ready` test), at most 10 s (`RD_HOLD_MAX_TICKS` 200). Meanwhile the plan's cover follows the *target* size (`DrawArgs::target_count`: the player's value once it has held 2 ticks), so the
   nodes load during the wait. Chosen over "keep the old real meshes outside the window" (needs the renderer to draw slots outside its window) because it touches only the apply step of the debounce.
   With `lod` off, no LOD drawn, or the window not shrinking: no wait (the old path, 10 ticks).
4. The cover mask is made for the window the frame will have: `DrawArgs::window_count` (`chunk_count` of the window key) is the size `shared_window` places, so the tick that sees a changed
   window size no longer hides the LOD over the columns the frame frees.
5. Counters for P19-6 (d): `ViewStats::upload_failed` and `mesh_gone` (in the `[lod] view ...` line of `MC_LOD_LOG`).
6. Bench spec keys `vamp` / `vspeed` (vertical triangle wave) and `rd_at` / `rd_to` (a render distance drop at a path tick), env-gated like the rest of `bench.rs`.

## Probe findings (rigs: `tools/scripts/lodhold_rig.py` scenes back / vert / rd, `--mode mp`, flash px, `diff`, `--rows-from`; picture sets in `U:/mcwt/reports/lod-fix-b-shots/`)
- **P19-5 (headless, `mc-lod/tests/side_budget_probe.rs`, `LODFB_PROBE_PRINT=1` prints it)**: side arena = 13 651 sections. Estimated sections with side data (levels 0-2 of the plan pyramid, 2-4 / 1-3 / 1-2 per node):
  balanced RD 12 / LOD 64: 38-82 %; RD 16 / 128: 51-116 %; RD 32 / 256: 44-101 % (hold cover) to 59-133 % (no cover); **fine quality (1 px) RD 24-32 / LOD 192-256: 173-443 %**.
  So the buffer is certainly too small at Fine and borderline at Balanced at the far settings: the silent no-AO sections are very probably this (candidate 1 of the report), not seed sourcing. Package C: counter + sizing / eviction.
- **P19-6 (vertical only)**: `vert` at pitch 50 and at pitch 8, 40 blocks at 0.5 b/tick, SP: no hole at all (clear px <= 172); the occlusion retest on vs off differs by 1388 px a picture, the run-to-run noise (same arm twice) is 1256: **(a) the two-phase occlusion is not the producer** in this scene. Left: (b) real-side culling at section crossings (needs the user's spot) and, for horizontal moves, (c) / (d); the `upload_failed` / `mesh_gone` counters now in the `[lod]` line say if (d) fires.
- **P19-2**: `back` at 1.5 / 3 / 6 b/tick, SP and MP (local server): 0 clear px and no flash frame after the join in either build. The rig pins the body at the start of the tick, so the lod tick sees the same position the frame sorts with: the 1 block tolerance is enough there; the speed tolerance cannot be shown by it. It is the proven-safe side (it only shrinks the mask by a column at speed); covered by the property test.
- **P19-9 (render distance 24 -> 8, 640x360, a picture a tick)**: MP before (integ-b29 + bench keys): sky-coloured holes in 20 pictures (ticks 31-52, up to 16 312 px, the annulus the real window gave up) until the distant terrain arrived; after: 0 pictures with holes, the window made smaller 33 ticks later (`[lod-rd]` log line). SP: 0 holes before and after (cover none: the distant terrain is resident). `U:/mcwt/reports/lod-fix-b-shots/rd-drop-24-8-MP-{before,after}-tick40.png`.

## Not done here (package C owns the files)
P19-5 side-buffer failure counter / eviction (`render-vk/src/lod/mod.rs`), P19-6 GPU stat `too_coarse` (`cull.rs`, `lod_cull.wgsl`).
