# gpu-cost-1: vignette skip, and what the GPU survey found (2026-11-19)

Survey and per-pass table: `U:/mcwt/reports/gpu-cost-survey.md` (RTX 4060 Ti stand-in at 2560x1440 / 3840x2160, three seeded scenes, RD 12 / 32).
Rig: `tools/scripts/gpucost_survey.py` (A/B, per-side environment), `tools/scripts/gpucost_diff.py` (picture gate).

## What changed
**Vignette skip** (`Game::render_vignette`): the vignette quad is a full-screen blend `dst * (1 - texel * b)`. Outdoors by day `b` eases to 0 within ~10 s and the quad changes no 8-bit
value (below `b = 1/1024` the shift is under a quarter step, rounding returns `dst`), yet it is a full-frame read and write every frame. Skipped below that threshold, GL state left as the quad left it.
A/B switch (not a setting, like the CLIENT-PLAN-3 / RD80 lossless savings): `MC_CP3_OFF=vigskip`.
Measured (same exe, A = `vigskip` off, 3 rounds interleaved, 1440p): village RD12 0.358 -> 0.288 ms (-19.6 %, rounds 0.358/0.358/0.359 vs 0.288/0.286/0.299); other scenes -5..-10 % within the
noise of that run; at 4K RD12 no change was visible (village 0.89 / 0.89): the pass-lap number (0.09 ms at 4K) overstates it, the saving is real only where the frame is not otherwise bound.
Picture: 7 screens scenes (HUD, chat, F3, animated HUD, forest, plains, night entities) pixel-identical to the skip off, except gui_f3 and anim_hud whose A-vs-A noise floor is the same (3015 px / 2578 px).

## Decisions (change freely)
- No new settings row: it is lossless, so it follows the precedent of the A/B env switches (`cp3_switch`) rather than a player option. Say so if you want a toggle.
- Tried and NOT landed: occlusion culling `Auto` starting at 1000 listed sections instead of 256. On the RTX at 1440p the culling costs 0.03-0.08 ms more than it hides at RD8-24 in forest and is neutral in
  plains, but at 4K (pixel-bound, the weak-GPU stand-in) the A/B showed no gain, and an iGPU's fragment savings from culling are likely larger: left at 256.
- Not done (ideas): the translucent layer is drawn twice (colour pass + depth-only twin with the full `fs_main`, 0.2 ms at RD32, resolution independent): the twin could be skipped
  when nothing drawn after it (outline, rain, clouds above 128, TAAU / SMAA depth reads) needs the water's depth, or use a lean fragment shader; fancy clouds are two passes (0.07 / 0.15 ms).
  LOD (off by default) costs 0.8 ms at RD32 on the RTX; left alone.
