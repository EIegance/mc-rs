# VOX-BELL-SPREAD (playtest 0719 V7, items 15 and 18)

Root cause (before: `U:/mcwt/reports/shots/vox-bell-spread/before_hang.png`, after: `after_hang.png`):
1. The bell hangs (a post, gallows, wall; feet + 2 or more). `vox_approach` found no standable cell within 1 block vertically, so the meeting area was empty and
   the gathering fell back to the alpha-4 walk to the bell block: the ring found no cell and `unwrap_or(c)` sent everybody to the bell block (audit F1/F2/F4).
   Fix: `vox_bell_floor` (the bell itself when villagers can stand beside it, else the standable cell 0..6 down and 0..3 out, once a day) is the centre of the
   flood, the ring, the Social-flag range and a show's walk. Tested for a bell hung at +2/+3/+4, on a post (+1, +3), on a wall (+1, +2) and at feet level, in the
   open and in a lane between houses.
2. Even with an area, the gatherers stood on a circle of radius 1..3 round a spot that was far out; on a narrow path most circle cells are not open ground and
   `cell = spot` piled the group on one cell. Now every gatherer holds a seat (`Plaza.held`): the first free cell of the flood's order (nearest by the walk from the
   bell), 3-4 blocks from the bell, at least 2 blocks from every other seat, for the day. No roofed cells (house interiors, porches; leaves excepted) are in the
   area. The radius grows (steps of 6, up to 32) until the flood holds a seat for every gatherer plus a quarter. No seat: the villager keeps its own schedule.
   Big village (more than 24 gatherers): 2-3 centres (bell floor and open places 7-14 blocks out), each group's seats nearest to its centre.
3. Food roles with both stalls taken take a seat near the stall (F3); the full ring of the old gather goes to a free cell 5-8 blocks out, never the bell (F2).
4. F4: everyone faces its nearest neighbour (a gathering/meal without a path looks at its own cell's side, not the bell block). F5: a villager at a show stops
   walking within 5 blocks (the ringer, Consul and the alarm's garrison walk on) and walks to the floor under a hanging bell. F9: only the own village's alarm makes
   a villager re-pick every tick.
5. User 2026-11-23, gatherings attended "most, by need": a villager with the goods of a work visit (`flag::CARRY`) skips the gather; the rest is the seat limit.
   Sickness / harvest / show attendance are still to do (LIVING-VILLAGE.md section 3 records the rule).

Decisions: seats are 2 blocks apart (integer cells; 1.5 is not reachable). The mingle move between spots is gone (seats are for the day; `plaza.mingle-ticks` only
paces a full-area retry); a later change can shuffle within the crowd. Old tests of spots-over-the-whole-area were adapted (mean distance 3.0, seats distinct).
The seat scan is O(area) until the first free cell; audit F13 (precomputed lists) and the shared `places.rs` service take over `held`. No setting, no packet or
world change (no COMPAT bump).
