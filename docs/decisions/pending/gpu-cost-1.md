# gpu-cost-1: two same-picture GPU savings (2026-11-19)

Survey and per-pass table: `U:/mcwt/reports/gpu-cost-survey.md` (RTX 4060 Ti stand-in at 2560x1440 / 3840x2160, three seeded scenes, RD 12 / 32).
Rig: `tools/scripts/gpucost_survey.py` (A/B, per-side environment), `tools/scripts/gpucost_diff.py` (picture gate).

## What changed
1. **Vignette skip** (`Game::render_vignette`): the vignette quad is a full-screen blend `dst * (1 - texel * b)`. Outdoors by day `b` eases to 0 within ~10 s and the quad changes no 8-bit
   value (below `b = 1/1024` the shift is under a quarter step, rounding returns `dst`), yet it cost 0.04 ms at 1440p and 0.09 ms at 4K every frame (more on shared memory).
   Skipped below that threshold, GL state left as the quad left it. A/B switch (not a setting, like the CLIENT-PLAN-3 / RD80 lossless savings): `MC_CP3_OFF=vigskip`.
2. **Occlusion culling Auto starts at 1000 listed sections** (was 256, `render-vk terrain/occlude.rs MIN_LIST`): on the RTX the culling costs 0.03-0.08 ms more than it hides up to about
   1600 sections (RD24) in forest, is neutral in plains, and wins 0.55 ms at 2800 (RD32). `MC_OCC_MIN_LIST=n` overrides (256 = old). `vk_gpu_occlusion=off/always` unchanged.

## Decisions (change freely)
- No new settings row: both are lossless, so they follow the existing precedent of A/B env switches (`cp3_switch`) rather than a player option. Say so if you want a toggle.
- Threshold 1000 is from RTX numbers only; an iGPU pays more per scope split, so the crossover is probably lower there (not measured; no iGPU).
- Not done (ideas): the translucent layer is drawn twice (colour pass + depth-only twin with the full `fs_main`, 0.2 ms at RD32, resolution independent): the twin could be skipped
  when nothing drawn after it (outline, rain, clouds above 128, TAAU / SMAA depth reads) needs the water's depth, or use a lean fragment shader; fancy clouds are two passes (0.07 / 0.15 ms).
  LOD (off by default) costs 0.8 ms at RD32 on the RTX; left alone.
