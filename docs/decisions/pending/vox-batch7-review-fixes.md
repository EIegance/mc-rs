# VOX batch 7 review fixes (builder, 2026-11-14)
- H1: a villager with `SLEEPING_NOW` runs its base tick with `living.sleeping = true` (no in-wall damage, as a sleeping player); reset after the tick.
- M1: `rt.assign_owner` (member -> leader) added beside `rt.assign` (tests keep the old map shape); a leader prunes only its own entries (a missing owner = whoever scans).
  Patrol members and squads now also need the same `vil.village` as the leader.
- M2: a target the leash check has not passed yet (`rt.leash_ok`) is checked on the very tick; passed targets stay on the 4-tick beat.
- M3: the offset shift wraps with `rem_euclid(24000)` (early villagers wake before the clock turns; the day key is the clock's day).
- M4: sleep tick wakes on a missing bed / WOKEN and the schedule sets activity IDLE when not lying.
- L1 bell.call-ticks honoured (CALL_TICKS const removed). L2 step cells accept passable plants/snow (not web, fire, portal).
- L3: the stuck reach 2.5 needs a clear ray to the bed. L5: bell alarm look at most once per 10 ticks per bell. L6: walks prune once per tick.
- L4 (decision, by design): the bell stand-in (gold block, id 41) is a full cube for an older client while the server's box is 8x9x8 px; accepted, that
  client may rubber-band on it. A smaller stand-in is a later option.
