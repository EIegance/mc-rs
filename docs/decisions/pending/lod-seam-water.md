# lod-seam-water: decisions (2026-11-21, slice S2 of lod-look-audit-1121, finding F4 / user note L-c)

- Built the user's T6 water band as chosen (docs/extensions/lod/BEST-LOD-TECH.md T6 (3)): across the last 8 blocks (`SEAM_WATER_BAND`, `parts/seam.wgsl`) inside the real terrain's outer edge the distant
  water top is kept under the real columns with alpha `a w`, `w = 1 - smoothstep(0, 8, d)`, and the real water takes `a (1-w) / (1 - a w)`, so the two layers' transmittance is exactly `1 - a`
  (one layer of water; the plain `a (1-w)` of the T6 text leaves 9 % too little at mid band). Same colour formula both sides (`water_rgba`), so a tint mismatch fades over the band instead of stepping.
- The seam distance is the bounding rect of the cover mask (`seam_rect`, the terrain's light ramp uses it too). The real side reuses the light ramp's varying (`d = 16 (1 - ramp)`): no new varying, no new vertex work.
  The LOD side gets the rect in a new last lane of its frame block (`Frame.seam`, `SEAM_BYTES`, `UNIFORM_SIZE` 9728 = the stride exactly).
- `water_overlap` (the black-dash fix of lod-look-2) stays for columns beside a hole INSIDE the covered area (not at the rect's edge): full alpha there, as before.
- The real translucent colour pass is marked by `aa.x = -1` (`pass::set_water_seam`; set only with a seam rect and only for the translucent colour pass), so the cut-out layer (alpha test) and the depth-only pass are
  untouched. Not only water is translucent in the real pass (ice, stained glass): they ramp the same way in the last 8 blocks. The LOD draws their tops in the same layer, so tops stay continuous; their sides
  would fade (rare, 8 blocks at the render edge).
- Risk to know: where the real edge has NO distant terrain beyond it (LOD still loading, world edge) the last 8 blocks of real water fade to the floor. With `lod` off the seam rect is None: nothing changes.
- Result (bench world, HO and OS spots, RD 32, ring 6, mean CIELAB dE of L against the real-chunk truth over +-12 px round the seam; `lodwater_band.py`): vanilla water HO 3.87 -> 2.22 (the two rows under the seam 17.7 / 13.9 -> 2.5 / 1.9),
  OS 7.05 -> 6.08; custom water tint 40E0A0 HO 3.28 -> 2.52 (12.3 / 10.4 -> 2.8 / 2.2), OS 6.74 -> 6.16 (12.7 -> 3.4). Pixels that changed elsewhere: 0.36 % of the frame, all on the seam lines.
- Rig-only: `MC_LODWATER_TINT=RRGGBB` (water tint of both renderers) was a local hack for the custom-colour shots, committed and reverted in the branch (never in the tip). Scripts: `tools/scripts/lodwater_band.py`, `lodwater_crops.py`.
- The rig's other seam counters (water streaks, shore outline, dark lines) did not move: the slice touches the colour of the last 8 blocks only.
- No COMPAT bump (no packet / block / world change).
