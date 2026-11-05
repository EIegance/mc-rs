# Pane post: the ray trace follows what is drawn (2026-11-04)

Playtest: a lone iron bar / pane was selected over its whole cell, so digging the block next to it broke the bar.
Cause: `World::ray_bounds_opt` (101 | 102 | 202) used 1.6.4's `PaneBlock.updateShape`, which gives a lone pane the full cell
(the '+'), while `bp_pane_post` draws and collides it as a 7/16..9/16 post.

Fix: with `bp_pane_post` a pane with no connection uses the post box in the ray trace (aim, server dig/place, hit chips).
The client outline (`special_shape`) and the collision (`pane_collisions`) already did. Switch off: unchanged (full cell).

Decisions:
- Panes with one or more connections keep the 1.6.4 shapes on both sides of the switch: they equal the modern arm shapes
  as bounding boxes (arm 7/16..9/16 wide, reaching the cell edge). The collision arm of a one-sided pane still stops at the
  cell centre (0.5), as 1.6.4 does; not changed.
- No packet / format change, so no COMPAT bump (the flag bit 5 of the Ext v2 set already reaches the server and client).

## Stained pane "double layer" (user 0.6.31)
Checked on Azure (lavapipe, GL and Vulkan native, `tools/scripts/bp_glass_shots.py` views `pane_front`, `pane_angle`, `pane_behind`:
lone pane, row of three, T joint). With `translucent_sort` on only the near sheet of the 2px pane shows from either side and no inner
arm/post face shows at the joint (every quad of `stained_pane.rs` winds outward, so the back-face cull drops the far one). With it off
the far sheet blends in (1.6.4's no-cull pass): that is the setting's off path, not changed. PNGs: U:/mcwt/reports/panes-a8ff.
