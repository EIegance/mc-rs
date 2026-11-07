# LOD ring (GP-0 + GP-1 R1), decisions made while building (2026-11-06)

Spec: `docs/extensions/perf/GPU-PLAN.md` (sections 2, 4.1, 5). User: D1 clock-locked RTX proxy (no admin, no system change), D2 `lod_ring` off until the seam
pictures are accepted, D3 visually lossless extras only as off-by-default switches; "a cheaper approximation that looks the same is preferred to byte-exactness of the far layer".

- **Setting**: `lod_ring` (Full Detail Ring, off) and `lod_ring_chunks` (Full Detail Distance, 2..32, 8) on Graphics > Distant Terrain, Live, `needs lod`. Ring on = `lod` on.
  Single-player worlds only, like `lod` itself (the cache is the local save's). Auto N (R4) and server LOD (R5) are not in this slice.
- **"Ready" is conservative**: a column goes to the distant terrain only when the plan's leaf node over it and every ancestor are resident AND the leaf has data
  (a leaf with no section is "ready" to the GPU walk but draws nothing: a chunk that just arrived would leave a hole). Proof sketch in `lod_ring.rs`.
- **N is Chebyshev, inclusive** (N = 8: the 17 x 17 columns round the player). Real meshes are built to N + 2 (hold) and freed past N + 3, only while ready;
  a column that stops being ready is meshed / drawn again at once. The plan's cover is N - 2 (the last two rings are resident before the real meshes go).
- **Same snapshot for all three users** (terrain list, cover mask, mesh queue), made each tick, so the real mesh and the distant terrain switch on the same
  command-stream position. The mask is sent every tick the ring moves (it used to go every 5th tick); only when it differs.
- **Look fixes, approximations on purpose** (judged on the seam pictures, not byte-exact):
  - still water top at 8/9 of a block (the flag `FLAG_WATER_TOP`, lowered in the vertex stage, level 0 only, and only while the ring is on so ring off is the old picture).
    Flowing water keeps the same 8/9 (vanilla lowers it by its level).
  - biome colour: NOT blended per section (spec asked for a palette); the far layer keeps one colour per voxel's biome: only biome borders differ, by sub-pixel to a few
    pixels of hard edge where vanilla blends over the user's blend radius. Palette stays an option if the pictures show it.
  - texture sampling: NOT `textureGrad`; the existing texel -> tile-average cross-fade by texels per pixel stays (it is the mip fade of the far layer).
  - lightmap lookup and fog are the terrain's for the default fog modes (checked by reading both shaders); the custom fog curve (`fog_mode` curve) is linear in the
    far layer, so a user with the curve edited sees a different fog slope at the seam.
- **Ingest**: with the ring on, block AND light changes of chunks beyond N - 2 are voxelized again 0.5 s after the last change (5 s inside). Arrival keeps the 3 s quiet.
- **GP-0**: per-pass GPU ms come from a begin/end timestamp pair round the native passes (terrain, LOD, water, particles) and each entity batch; no extra flush. They are
  read back when their frame's query slot is reused (8 frames), so compare medians with `gpu`. `g_rest` is not a column (the lag differs); the gate script prints it.
- **Proxy**: `gpu_gate.py --proxy 4k` (3840x2160, 4x the pixels). To lock the clocks, the user runs `python -I tools/scripts/gpu_gate.py lock-help` (admin `nvidia-smi --lock-gpu-clocks`).
- Seam scenes are four compass cameras at the bench world's spawn (the world has what it has there), not hand-picked biomes.

## State at the stop (2026-11-06, user needed the PC) and next steps
- Built (release, `vulkan,perf-layer`) and ran; unit tests passed at the first commit (84ab2ad7a: lod_ring, lod_client, lod_cfg, lod_render, mesh_queue, render_world, bench, mc-lod, mc-settings, render-vk gpass / lod).
  The later edits (lod_tick call in `tick_remote`, `LodClient::draw_wait` retry, `[lod-ring]` / `[lod] age` log lines, fresh-world scripts) compile and ran in the pictures but their tests were
  NOT rerun; `preland.py --quick --local` and clippy were NOT run. Next: run both, fix what they say.
- **Found bug, fixed here**: `lod_tick` (cache ingest AND the drawing side) was only called from `tick_remote_network` (the downloading screen), never in normal play (`tick_remote`), so `lod` did
  nothing in a playing game. It is now called at the end of `tick_remote`. This turns `lod` (default off) on for real: the user should know before judging LOD itself.
  `LodDraw::start` also needed the terrain to exist; `LodClient::draw_tick` now asks again once a second until it does.
- The game reads `rust-graphics.txt` only to migrate; once `rust-extensions.txt` exists it is the store (harness deletes it per run; `MC_OPT_<KEY>` also works).
- Seam pictures (U:/mcwt/reports/lod-ring/, 1920x1080, bench world, N = 8, RD 16/24/32, scenes S and E, pans, heat maps, numbers.txt): ring vs ring-off differs in 6.8-8.4 % of the pixels; the run-to-run noise
  of the same ring-off run is 2.7-3.5 % (leaves), the control N = R (ring on, nothing left to the distant terrain) is at the noise floor (2.8-3.4 %). The heat maps put the difference in the far band
  (horizon edge, beach / hills: sub-pixel to a few pixels of outline) and in leaf flicker. Pans: mean |d| between neighbours 11-14 for ring off and ring on alike (no extra popping). Not yet looked at
  zoomed in; the user judges from the PNGs.
- GPU gate (1080p, RTX 4060 Ti unlocked, proxy none, other builder on the CPU, 2 rounds, warm 1200 so rd32 was still filling in places; medians, ms): gpu p50 off / ring8: rd16 0.90 / 0.71 (terrain 0.45 -> 0.28, lod 0.35 -> 0.32),
  rd24 0.90 / 1.03, rd32 0.86 / 0.98 (terrain 0.45-0.47 -> 0.46-0.47, lod +0.06..0.08). So on this card the ring does not lower GPU ms at rd24/32 (the real terrain is already cheap: GPU culling, occlusion, fog);
  fps / cpu figures are noise-dominated (18..970 fps between rounds: the world was still loading). The 4k proxy (`--proxy 4k`) was NOT run, nor a longer warm. Next: `gpu_gate.py run ... --proxy 4k --warm 2400`, 3 rounds, when the PC is free.
- Not done: mesh-worker busy / RSS / GPU memory table (spec step 7), the biome palette and textureGrad (approximated, see above), R2..R5, Auto N.

## Finish pass (2026-11-07, merged onto main at 4e540563, clippy fixes 80b77b515; PRELAND OK)
- Merge conflicts: `bench.rs` (main had added the same `yaw` / `pitch` keys as `look`: main's kept, the branch's duplicate fields dropped) and `docs/ref/SETTINGS.md` (regenerated). The cheap-culling
  `mask_epoch` needs nothing more: `WorldRenderer::replace` (which `free_columns` calls) bumps it. Clippy fixes: `div_ceil`, `is_multiple_of`, dead-code allow without `vulkan`, `ringed_len` test-only.
- `lod_tick` now also runs in playing games (was only the downloading screen): `lod` (default off) really does something in play now; judge `lod` itself with that in mind.
- GPU gate, RTX 4060 Ti, clocks NOT locked (needs admin; 2595 MHz at idle, max 3165), 2 rounds, warm 1800, spin 400, medians, gpu p50 ms off / ring N=8:
  1080p: rd16 0.98 / 0.85, rd24 1.04 / 0.94, rd32 1.11 / 1.09.  4k proxy: rd16 1.89 / 1.81, rd24 2.00 / 1.88, rd32 2.05 / 1.99.
  The gain is the terrain pass (rd16 0.46 -> 0.39 at 1080p, 1.08 -> 1.03 at 4k) and shrinks with RD; the lod pass is unchanged (0.36-0.40). Small: 0.01-0.13 ms. fps +2..10 %. No mesh worker / RSS table.
- Seam pictures: `U:/mcwt/reports/lod-ring-2/` (+ `zoom/`). Looking at the zoomed crops: the far layer loses the leaf cut-outs and the block texture detail (flat tile colours; trees become solid
  blobs at N = 8), mountain shading flatter, and dark streaks appear on far water / beach edges that vanilla shows less of. This is a visible look change at the seam, not only sub-pixel: the user decides.
