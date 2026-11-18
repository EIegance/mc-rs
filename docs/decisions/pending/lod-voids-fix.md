# lod-voids-fix (2026-11-16)

- Cover-mask fix: `lod.wgsl` `cpos` includes `frame.camf.xz` (frame.cam is the floored camera). Test: `the_cover_mask_cuts_on_the_chunk_plane_for_a_camera_between_blocks` (camera x 20.5).
- Seed shade floor: air of a seed-made L0 section has sky >= `SEED_SHADE_SKY` (12; 9 was tried first and still rendered dark grey, pixel 28 of 255 vs 51 at 12, real-chunk recesses are lit by sideways light). Water keeps its falloff. SAMPLER_VERSION 1 -> 2 (cached seeds purged).
  Side effect: `seal_caves` (level 2+, sky-0 air) no longer sees seed recess air as dark, so far seed recesses show as shaded air instead of rock-filled.
- COMPAT 39 -> 40: integ-lod and the villager AI branch both claimed 39 (compat-audit-1116 item 3); this branch is the second, so it takes 40. If the AI branch lands second, it takes 41 instead (or this one drops to 39).
- `lod_spots.py` reads zstd chunks (`pip install zstandard`).
- Open: with the exact mask a thin black crack can show along a +Z/+X ring edge over water at a low camera (scene OC in lodint-shots Part 3); a +-0.05 block overlap band would close it.
