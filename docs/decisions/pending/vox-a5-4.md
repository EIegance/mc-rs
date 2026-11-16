# VOX A5-4: meeting area, groups, food hand-outs (decisions)

Code: `world/vox/plaza.rs` (all of it), small hooks in `schedule.rs` (gather pick, Social flag, dispatch line), `beats.rs` (thunder cancel also for
`PHASE_PLAZA`, `vox_beat_pair_ph`), `show.rs` (food in the hand). Under `vox-village-work`; off = the alpha-4 gather, byte for byte.

1. **Spots start 3 blocks from the heart block** (ring 3-10 as in village-life-review idea 1), not "everything but the 1-cell neighbours": the greedy order is
   distance to the heart block, so a ring of 1-2 would put the first group against the bell. A tiny room (nothing at distance 3) takes cells at distance 2+, 2 apart.
2. **Groups use two hash choices** (the group of `hash(uuid, day)` and of a second hash, the emptier one wins) so groups really are 2-4 instead of a lottery;
   still no `Random`. Friend pairs (found while a player is near, as in A3-6) share the group of their pair hash. The group is made at the first pick of the day
   and kept (`Plaza.slots`), the circle cell is made once per mingle epoch (3 block reads), not per pick.
3. **The count of gatherers** is made at the area's flood (adults within `beats.points-radius`, one entity query per village per day), not read from the dawn
   record (that one is yesterday's and 0 on the first dawn).
4. **Plazas are keyed by the heart block** (`plaza_key`), not by village index: the lazy build at the first gather after a load has only the bell.
5. **Hand-outs take straight from the store / inventory** at each hand-out; there is no "take 8 at gather start and return the left-overs" step (nothing to
   return, A5-3's deposit logic stays untouched). Source: the store at the food role's workstation (A5-3 fills it), else its own inventory; with both empty it does
   nothing and the alpha-4 sharing runs. The receiver is the nearest adult within `handout.range` below `food.share-take` points that was not fed today (`FED`).
6. **The toss is visual.** 1.6.4 villagers have no item pickup, so the food goes into the receiver's inventory at once; with a player within
   `beats.player-range` a real item entity flies the same way (pickup delay 32767, 12 ticks left of its life: nobody can take it, it vanishes). No audience: nothing
   is spawned.
7. **The food in the hand** reuses the runtime `CARRY` bit (cleared by the goal's stop) plus the GATHER activity, so no new activity code and no protocol change
   (COMPAT not bumped: no packet, id or world format changed). Bread / cooked porkchop / cooked fish by profession (cosmetic, not the item given).
8. **Social flag** = the villager's cell is inside the area's range (`in_plaza_range`), for the gather and the meal; no area (switch off, no open ground):
   the alpha-4 neighbour count. Removes the per-villager 6-block entity query of every gather / meal goal.
9. **Not done here (not in A5-4's file list in ALPHA5):** the moon week (rest day / doubled watch), profession hours and the per-villager duty of the day. They
   need a day-type input to `rules::activity` and the schedule frame (`schedule.rs`, `rules.rs`, `events.rs`): a separate slice.

## Bench (Oracle VM, PMU; `TOWN_BENCH=plaza`, new phase in `town_bench.rs`: dawn flood + the next day's gather 9400..9800, 200 villagers, hung bells)
- A5-4 on: mean 5,444,377 instr/tick (27,222 per villager), peak 38.5 M instr at tod 9602 (3.42 ms cpu).
- `TOWN_WORK=0` (alpha-4 gather): mean 5,473,366 (27,367 per villager), peak 49.6 M (4.20 ms). So the area is not dearer than the old gather (the
  per-villager 6-block entity query of the Social check is gone); the peak at the gather start is lower. The flood itself (<= 2,000 reads once a day per village) is below
  the bench's noise. Note the bench's own bells lay on the ground (do nothing); the new phase hangs them.
