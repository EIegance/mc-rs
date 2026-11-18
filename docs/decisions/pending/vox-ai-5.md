# vox-ai-5: stand cells and giving way (VOX AI slice 5, report M6 / F8)

Code-only slice (not compiled by the author; a builder compiles and tests it).

- **Claims** (`world/vox/stand.rs`, `rt.stand`): cell -> (villager, last refresh); a claim lives 100 ticks without a refresh, the running goal refreshes every
  20 ticks, the goal's stop releases it (kept when the next goal walks to the same cell, the AI-3 path-keep rule). Runtime only.
- **Where**: gathering and meal -> a ring 2..=4 blocks out (<= 20 sq blocks, so inside the 5-block reach), even x+z cells first (no shoulder-to-shoulder),
  cost = distance from the walker + 3 per ring + 6 for odd cells (a walker takes cells on its own side, nobody crosses the crowd). Station / beat place -> the
  nearest free side, then the diagonals, then 2 out. A beat place that is itself a standable cell is stood on (K_DOOR on its deeper cell, M10). Meeting area:
  the plaza skips held cells round its circle; food roles take the other stall when theirs is held. Bed: unchanged (`vox_approach`).
- **Arrival**: WORK is "within 1.5 of the stand cell" (was 4 blocks of the station through walls); stuck short of it for 100 ticks within the old 4 blocks
  still counts. K_DOOR is "within 1 of its cell" (it stopped in the doorway, 2 blocks short). Gathering keeps the 5-block reach; the loiter walks back to
  the own cell, and about once in 400 ticks steps to the nearest free ring cell (the random loiter piled them up).
- **Giving way**: only on the 40-tick progress beat of `vox_walk_to` (no per-tick query). Walker vs walker: the lower uuid hash goes on, the higher steps
  off the line and waits 15 + 15..29 ticks; the roles never swap (no pushing loops). Walker vs stander running the VOX goal: one nudge, the stander steps
  aside (level or one down, never onto a block), waits until 40 ticks after the nudge, steps back. A stander that holds (asleep, seated, guard post / patrol /
  muster) or is no VOX goal is stepped around. Past the first ladder stage (100 ticks) the AI-1 ladder takes over as before.
- No new settings (constants in code), per the brief.
