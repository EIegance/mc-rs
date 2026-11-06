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
