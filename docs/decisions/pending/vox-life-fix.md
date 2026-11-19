# vox-life-fix (user playtest 0.7.16 items 15-16)

Branch `vox-life-fix`. Spec: the brief (items 15 and 16), `docs/extensions/villagers/LIVING-VILLAGE.md` section 1.

## Decisions (nothing the spec settles; closest option taken)

1. **Meal on the area too.** The 11000-12000 meal used `PHASE_MEAL` = the ring round the bell, which is where "they walk to the bell constantly" came from after the
   gather was already spread (A5-4). The meal is now picked as `PHASE_PLAZA` (the area's spots); `vox_plaza_tick` already ate / deposited at meal time. The
   friends-walk-home beat accepts `PHASE_PLAZA` as the meal.
2. **Spots by farthest-point sampling**, not nearest-first: nearest-first put the first groups (a 12-villager village has 4) on the ring 3-4 blocks round the bell.
   The spots come in rounds of one spot a group (`plaza.round`), each round farthest-point sampled against itself and the round before, so no two groups
   share a corner and a group's next spot is on the far side. Spots are now 4+ blocks from the bell (3 when the ground is tight) and inside `plaza.radius - 1`.
3. **No fall-back to the bell**: a gatherer that gave up its spot (`unreach::SPOT`) wanders instead of walking to the bell. Elders / reading librarians no
   longer have a "seat at the bell" (the `PHASE_GATHER` loiter branch): they sit (`act::SIT`) in their group's circle. Food roles face the nearest villager.
4. **Kept on purpose:** alarm / rung bell (run to the bell), Consul rounds, guards' muster, event shows (funeral, promotion ... at the bell), the dusk watch of the
   children (they face the bell to wave at the marching guards, 500 ticks), hide-and-seek's seeker counting at the bell, the larder / chest walk. Say if any of
   these should move to the area as well.
5. **Farmer:** nearest-cell-first from a queue (1.14 picks near itself) instead of the radial list cursor (8 cells per 20 ticks, the pick waited for a 20-tick
   boundary); works within 1.5 blocks (was 2.5); stuck cells dropped after 80 ticks without headway (was 400). `farm.check-ticks` now means the cooldown x2 and
   `farm.cells-per-check` the re-reads per tick; the registry tooltips are unchanged (same keys, defaults).
