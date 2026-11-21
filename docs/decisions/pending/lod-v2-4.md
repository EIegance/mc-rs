# LOD V2-4: fill plane, surface-true tops, mean light (branch lod-v2-4)

Spec: V2-PLAN D3 "fill plane" + row V2-4. Format: `codec::FORMAT` 6, `lod_channel::VERSION` 7, `COMPAT` 47, `SAMPLER_VERSION` 6 (all caches and stores rebuild through the lazy path).

- **Fill plane**: `Section::fill` (levels >= 1, absent = derived: opaque 255 else 0, so a flat section stores nothing). Mip = mean of the 8 children (`mip::reduce_fill`, half up);
  sealed cave voxels are 255; a base voxel kept by `downsample_over` keeps its fill. Far seed sections (levels >= 2) get the ground's share of the voxel (`ground_fill`).
  Codec flag bit 4 appends 32768 bytes (zstd makes it ~1-2 KB). The version hash covers the plane.
- **Mean light** = the reverted f8153b77c rule (mean of non-opaque children), unchanged; it rides the same bump.
- **Mesher** (`mc-lod/src/surf.rs`): a top (opaque, nothing opaque above) is drawn at `round(fill*16/255)/16` of its voxel (min 1/16). Word 0 bit 30 (free on opaque faces) +
  biome byte `drop<<4|lift`: up face and the top edge of side faces drop; **step walls** (the hidden face of the taller of two tops that differ, bottom lifted to the lower top);
  skirts and cut walls of a lowered top stop at the ground (skirt marker is now 0xF8|drop8, `SKIRT_BIOME` = 0xF8). Merge key includes the byte. Enabled when the section or a
  neighbour holds a plane; otherwise the old mesh bit for bit. Shader: `place()` moves the vertices and crops the side texture, no AO on step walls.
- **Morph (decision)**: the landed level morph aimed at the mip's rounded-up top; with mean tops that would lift twice. Chosen: the morph is OFF by default (`MC_LOD_MORPH=1` brings the
  old behaviour back for A/B; a section with a plane is never morphed). Retargeting the morph to the parent's surface top needs a signed fractional rise in the quad (no bits left for walls) and was not done.
  Thin dither (the other half of the user's answer) is untouched.

## Evidence (RTX 4060 Ti, 1080p, RD 32, bench world, lod_quality fast so L0|L1|L2 borders are in view; rig `lod_look_shots.py`, `U:/mcwt/reports/lod-v24-rig/`)
- Geometric step at a level border (unit test `the_level_border_step_halves_with_the_fill_plane`, hills, mean |top L - top L+1|): L0|L1 1.08 -> 0.44 blocks, L1|L2 2.20 -> 0.90 (-60 %).
- Rig level step (excess |dY| across level edges): DS 11.5 -> 9.7, E 6.5 -> 5.6, W 4.4 -> 3.8, FS 4.8 -> 4.8, S 5.4 -> 5.3, N 3.7 -> 3.7 (-13 to -15 % where borders are in view; the -50 % target is not met on this picture metric).
- E terrain 256-512 band ssim vs truth 0.363 -> 0.579. Far terrain is smoother and lower (no floating terraces, lakes sit in their valleys); pairs in `U:/mcwt/reports/lod-v24-shots/`.
- Quads at RD 32: 6.83 M -> 7.96 M (+16.5 % all levels). The rig's forced-level sweeps (finest level 1/2/3) draw no near ground in either build (pre-existing: sweep numbers are noise).
- GPU (gpu_gate, RD 32, 1080p, 2 rounds interleaved, medians): LOD pass 0.55 -> 0.54 ms, frame 1.18 -> 1.17 ms (neutral); CPU main 0.397 -> 0.395 ms.
