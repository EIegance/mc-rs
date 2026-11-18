# vox-fix1: threats slice of the batch-2 audit (U:/mcwt/reports/vox-batch2-audit.md)

Fixed: T1 (`/time set` back: a Tell/Strike on any other day than its own ends in Aftermath; `last_end_day` / `born_day` clamped to the
day, also for the early roll), T3 (`Ledger::footing_first`: a mason works on the open junk entry below a picked one first), T4 (a mason
waits while a player or mob box overlaps the cell), T5 (wind-down: a sapper at the muster goes through `vox_siege_straggler`), T6
(`next_role_within`: roles the points left cannot pay are skipped), T2, T12, T8.

Decisions:
- T2: threat mobs are simply not written with their chunk (autosave included); the horde of a saved night is lost, it does not refill.
  A threat in Strike with no mobs left ends at the withdraw time as before.
- T6: `spawned` is not re-seeded; the affordability filter is enough (a reloaded strike spawns the cheaper roles it can still pay).
- T8: the plain (non-siege) spawn path takes the siege's unseen spawn cell: it waits while every cell is watched.
- T4: the mason waits (entry kept, no state change); it is picked again until the cell is free.
- Not done: T7 (blast centre of a hamlet sapper), T10 (door hinge), T9 (slice 2's file).
