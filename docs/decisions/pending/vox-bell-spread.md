# VOX-BELL-SPREAD (playtest 0719 V7, items 15 and 18)

Root cause (two parts):
1. A bell hung so villagers walk under it (post, gallows, well roof: feet + 2 or higher) had no standable cell within 1 block vertically, so the meeting area
   was empty and the gathering fell back to the alpha-4 walk: the ring of stand cells found nothing and `unwrap_or(c)` sent everybody to the bell block itself
   (audit F1/F2/F4). Fix: `vox_bell_floor` (the standable cell under or beside the bell, 0..6 down, 0..3 out, once a day) is the centre of the flood, the ring and the
   Social-flag range; the ring fallback is a free cell 5..8 blocks out, never the bell block.
2. Even with an area, the gatherers stood on a circle of radius 1..3 round the group's spot; on a narrow path most circle cells are not open ground, 12 tries failed and
   `cell = spot` piled the whole group on one cell. Fix: every gatherer holds a seat (`Plaza.held`) picked from the flooded open cells nearest to its group's spot, at
   least 2 blocks from every other held seat, `plaza.keep` blocks from the bell; the area has no roofed cells (8 blocks of roof test, leaves excepted) so house
   interiors, porches and arcades are no seats; the radius grows (steps of 6, up to 32) until the flood holds a seat for every gatherer plus a quarter. No seat free:
   the villager keeps its own schedule (work place / home), it never goes to the bell.
3. Food roles with both stalls taken take a seat near the stall (audit F3) instead of stacking on stall 0.
4. Audit F5 (small part): a villager at a show clears its walk when it is within 5 blocks (the ringer, the Consul and the alarm's garrison walk on); F4: a gathering or
   a meal looks at its own cell's side, not at the bell block; F9: only the villager's own village's alarm makes it re-pick every tick.

Decisions: seats are 2 blocks apart (integer cells: 1.5 is not reachable, diagonals are 1.41); the seat scan is O(area) per pick at a mingle epoch (audit F13 says
precompute per spot later, with the shared `places.rs` service: the `held` map and the `none` slot flag are the part to move there). No new setting; no packet or
world change (no COMPAT bump).
