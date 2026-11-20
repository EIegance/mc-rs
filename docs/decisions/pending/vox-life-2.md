# vox-life-2 (user playtest 0.7.17 items 18 and 23)

Branch `vox-life-2`. Spec: the brief; `docs/decisions/pending/vox-life-fix.md` for the area this builds on.

## Item 18: the meeting area scales with the crowd

- **What still went wrong in a big village (probe, 60 villagers on the 0.7.17 code):** 746 goal samples in `PHASE_PLAZA` with a target cell within 4 blocks of the bell, 22 villagers
  idle within 2.5 blocks of it, 28 look samples at it. Cause: the area was always `plaza.radius` 10 (about 300 cells, 24 spots, spots 3 apart); 20 groups did not fit, so groups shared
  spots and `vox_stand_free` pushed members to circle cells 2-3 blocks from the bell. The meal and gather were already on the area (vox-life-fix); no goal still targeted the bell block itself.
- **Fix:** `vox_ext::work::plaza_scale(cfg, gatherers)`: the settings are the minimum, a crowd gets about 12 cells each, so radius = max(`plaza.radius`, ceil(sqrt(12 n / pi))) up to 32
  (60 villagers: 16, 80: 18), max cells follows the disc (up to 4096), max spots 2 per group (up to 160), spots 4 blocks apart above 24 gatherers. Keep-out ring round the bell
  (`plaza_keep_out`): 2 blocks in a small village (as before), a third of the radius (3-6) in a wide area; spots start 2 blocks beyond it, a member's circle cell is never inside it.
  The Social flag uses the village's own radius (`Plaza.radius`). 12 villagers: same radius, cells, spots as before.
- The gatherers are counted before the flood now (once a day, same query as before); the flood of a big village reads up to ~4x more cells, billed to the dawn budget as before.
- **Left as is (kept on purpose, vox-life-fix item 4):** alarm / rung bell, Consul rounds, muster, event shows, the children's dusk watch, hide and seek counting, the bell-chest walk of a hungry
  villager (it stops 3.5 blocks from the chest, not on the bell). Walkers crossing the area to a far spot still pass the bell (pathing is vanilla).

## Item 23: farmers plant empty farmland from the station store

A farmer already planted empty farmland from its pocket; the pocket only filled from harvests (user 2026-11-16: no free seeds), so a new field stayed bare. It now takes the planting item
(seeds, carrot, potato: most held first) from its pocket, else from its station's store (what a player put into the station, or the harvest's spare seeds). No seeds anywhere: bare as before.
Seeds still in the store at the end of a pass are composted as before.
