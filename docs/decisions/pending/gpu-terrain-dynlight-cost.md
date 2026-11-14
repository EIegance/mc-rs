# GPU terrain cost 0.7.8 -> 0.7.11 (flight compare), measured 2026-11-14

RTX 4060 Ti, 2560x1440, RD 20, SMAA, aniso 4, shine emissive, solid split on; `gpu_gate.py --still`, terrain pass GPU ms (median).
Session-to-session noise is +-0.05 ms: only interleaved numbers compare.

- 0.7.8 vs 0.7.11, no lights: 0.77 -> 0.82 (3 rounds, interleaved) = +6 %. Not the flight's +27 %.
- Anisotropic off / 4 / 16 on current main: 0.83 / 0.83 / 0.84. The AF taps (5e140b488, 4cb41b481) cost nothing here: NOT the cause.
- Dynamic lights (0.7.11, probe `near:N`, level 14 ring at 4 blocks): 0 lights 0.82, 1 light 0.88, 4 lights 1.11 (+35 %); 0.7.8 (per vertex) 0.77 at any N.
  The flight's jumps (740 / 1045 / 1285 us) match 0 / ~1 / ~3 lights: burning zombies in daylight are level 15 sources, 31 zombies were in view.
- A frame with any light switches every terrain draw to the lit pipeline variant: ~+0.09 ms even when no section is touched (`MC_GFX_DYN_PROBE=far`, +-0.05).
- Tried, no gain (reverted): loop over a uniform counter instead of the mask's set bits, skipping the cone reads when no light has a cone,
  lit vertex shader with the plain fragment shader. All within noise of the shipped shader.

Conclusion: the cost is the per-pixel light (ILLUM-EDGES, user-asked), so it stays. Proposal (user decision): make `Fast` (<= 8 lights) light per vertex again
(the 0.7.8 cost, no lit pipeline variant), keep per-pixel for `Fancy`; or cap Fancy's count lower than 32 for far lights.
Landed here: flight recorder columns only (`dyn_lights`; `gpu` / `g_*` statistics skip frames without a GPU readback).
