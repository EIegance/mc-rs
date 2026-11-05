# Ice and water render together (user 0.6.31 playtest), 2026-11-04

Reproduced on Azure (lavapipe, GL and Vulkan native; `tools/scripts/bp_glass_shots.py` views `pond_*`, `tank_*`, `shelf_*`, world `bpglass`
x 84..93 frozen pond and tank, x 40..49 shelf pond). PNGs: U:/mcwt/reports/icewater-adbdd (before_sortOff = the 0.6.31 look, before_sortOn =
main at 9e0606639, after_* = this fix).

- **Ice vs water needed no culling change.** The 1.6.4 rules already give modern's picture once `translucent_sort` is on: ice draws its face
  against water (`IceBlock.shouldSideBeRendered` with the mirrored face), water draws no side/bottom against ice, its top face under ice stays
  (0.89 high, a 0.11 gap under the ice as in modern; no z-fight: inset 0.001 and another plane). Seen from above, from under the sheet, from
  the side and inside a tank: no missing face, no doubled face, no flicker. The 0.6.31 defects (dark holes, ice faces hiding the water behind
  them) came from the old fancy depth-only pass: that is the `translucent_sort` off look, unchanged (vanilla-look gate).
- **Water over air** (coordinator's second report, "you can see where there is no water below"): the reversed copy of every water face made
  the water's bottom and inner side faces show from above through the surface as light shapes. Now only up-facing water quads (the surface)
  get the reversed copy (`Tesselator::mirror_up_quads_from`); side and bottom faces face their air side only. From above an air pocket
  shows as dark as in vanilla fancy (the pocket itself), not as a light face.
- Cost: seen from inside the water, a water face against air (the wall of a tank, a pool lip) is back-facing and no longer drawn, so the
  water ends there instead of showing its wall. The view from below keeps the surface. A camera-dependent doubling would restore the wall;
  not done.
- No packet / format change; no COMPAT bump. `translucent_sort` off takes the old path (no mirror at all).
