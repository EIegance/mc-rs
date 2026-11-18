# RD80-CPU-3: client CPU at render distance 80, slice 3 (translucent sort, sprite catch-up, shared opaque list)

Source: `U:/mcwt/reports/client-rd80-cpu-audit.md` items 5, 7, 9. Same picture, no setting, no COMPAT bump (client only). Branch `rd80-cpu-3`.

Decisions:
- Item 5a (`update_translucent_sort`): `translucent_sort::quiet_slack` gives, with `moved_enough`'s answer, the distance the eye may move before an entry could need a sort
  (two sufficient bounds, the larger taken, 1 % off). The frame's scan of all entries is skipped while the eye stays inside the smallest slack of the last scan that found
  nothing to sort; a new source, a finished sort or a window change clears it. Property test over 20k random sections against `moved_enough`.
- Item 5b: the colour pass of the translucent layer reuses the sorted order when its draws and camera equal the last sort's (as the depth-only twin always did).
  Only helps a camera at rest (the draws and `cam` must be equal).
- Item 9 (`bring_sprites_up_to_date`): the scan's result (sprite bits of the visible sections) is kept for (sprites behind, `AnimSlots::gen`, visible bitmap stamp); `gen`
  moves when a slot gains or loses lists-and-sprites or its sprites change, or the window is made again. Only a scan that ran to the end is kept. Only helps while the
  visible epoch stands (camera still).
- Item 7 (render-vk `cull_pass`): the cut-out pass queued right after the solid pass of the opaque layer takes `scratch.list` as the solid pass made it (same draws, layer,
  waiting set) instead of walking the draws again. Exists only with `vk_solid_split` on (auto: iGPUs); on the user's RTX 4060 Ti the opaque layer is one pass, so there it does nothing.
  Not done (audit "later"): the cull compute reading the visible bitmap itself; the `draws.to_vec()` copy stays (a memcpy).
- Kill switches (same exe A/B): `MC_CP3_OFF=tsortquiet,wsortreuse,animseen,oplist`; run-time toggle `MC_GFX_DIFF=rd80_cpu3` (`gfx_toggle`) for the picture gate.
- New: frame-log span `anim_catchup` (in `stress.py` SPANS), scenario `farwalk80d` (0.22 blocks/tick), `tools/scripts/rd80_cpu3_ab.py`.

## Measured (PC, RTX 4060 Ti, 1080p, dist cross-build, dedicated server view 20 + far ring 80, LOD on, MC_NO_FOCUS=1; 3 interleaved A B rounds, 0 other clients)
A = the four switches off (same exe), B = default. Medians; raw `U:/mcwt/reports/rd80-cpu-3-ab.txt`. Main thread ms per frame:

| scenario | main A | main B | p99 A / B | spans A -> B (tsort, t_wsort, anim_catchup) |
|---|---|---|---|---|
| still (far80d) | 2.18 | 1.48 (-32 %, B lower in 3/3) | 7.8 / 5.6 | 0.150 -> 0.004, 0.135 -> 0.026, 0.276 -> 0.107 |
| walk 0.22 b/tick (farwalk80d) | 2.78 | 2.71 (noise) | 8.8 / 9.0 | 0.196 -> 0.170, 0.203 -> 0.201, 0.380 -> 0.364 |
| fly 1 b/tick (farfast80d) | 3.54 | 3.51 (noise) | 14.8 / 14.8 | 0.288 -> 0.280, 0.232 -> 0.232, 0.481 -> 0.463 |

The gain is the camera-at-rest case (what the audit says: "still"); a moving camera changes `cam`, the eye slack and the visible epoch every frame, so nothing is skipped. Render thread
(`rt_work`) and `gpu_ms` are not changed by items 5 and 9; in still they moved with run-to-run state (A round 2 looked like B), not with the code.
With `vk_solid_split=on` (the iGPU setting; item 7), 2 rounds: still main 2.06 -> 1.82, rt work 2.44 -> 2.26; fly rt work 3.43 -> 3.35 (`rd80-cpu-3-ab-split.txt`). Small, in the noise of the PC; not measured on an iGPU.

## Picture
`front_to_back_diff.py --key rd80_cpu3 --n 600` (`U:/mcwt/reports/rd80-cpu-3-gate*.txt`): default config sg_village 592/600 (the no-op key `particle_culling` gives 592/600 on that scene too:
VK11's coplanar-tie noise), sg_mountain 600/600, sg_cave 600/600, water 599/600, view_water 600/600. With `MC_GFX_VK_SOLID_SPLIT=on` (the shared list is used: 600 times per scene) village 595/600, mountain 600/600,
cave 600/600. The A/B still shots: A vs B 19,029 of 2,073,600 pixels differ, inside the run-to-run noise of earlier slices (13-17k).
