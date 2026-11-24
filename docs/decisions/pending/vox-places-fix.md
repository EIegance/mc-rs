# vox-places-fix (post-land review `review-places-1124`, R1-R6 + R8-R10)

Decisions taken alone (closest to the review / the user's rules):
1. R1: a hurt villager's meal is `PHASE_MEAL` at its bed (walks to the bed's approach cell, eats from pocket / station store). Gather and shows stay
   `Away::Home`. A hurt villager with no bed comes to the meal like the others. A slow heal for hurt non-guards is still a user call (not done).
2. R4 "claim on commit" is done with a probe flag around `vox_pick` (`PlacesRt::probe`): every claim made inside a pick only looks (no hold taken, moved
   or released; a Full answer still notes the asker's own `full_until`), and the answer is stored in `pending`. `vox_goto(PHASE_PLAZA)` commits it (`place_commit`, the exact cell or nothing).
   Ring, chest and event claims already claimed for real in `vox_goto`, so the probe alone fixes them. Direct calls of `vox_plaza_gather` (tests) still claim.
3. R5: a "bad" target applies only to fresh walks starting within 4 blocks of where the failer gave up, and never while an alarm rings at the walker.
   No per-phase flag was added (the position rule already covers the refuge/muster case).
4. R6: any given-up walk whose best distance came within 8 blocks of its seat reseats (`place_shuffle`) before setting the unreach; applies to the plaza
   tick, the show tick (seated only) and the plain goal tick (work/claim/gear/beat/ring seats).
5. R2: keeper claims use `Ask::no_queue` (Full, no `full_until`, holds untouched); in the `near` loop only the first stall may queue; a food role
   queued at a stall keeps that stall first; a wait moved between two queues of the village keeps its `since`.
6. R3: stall queue cells: not the floor, >= seat_keep from the bell and the floor, nearest the stall then farthest from the bell. Chest (bell within
   8 blocks): no seat on the floor or the bell column, no waiting cell within 2 blocks (3 pushed the waiting cells behind the chest and walkers
   climbed over it, `places_p2_tests` chest crowd).
7. Also done (cheap): R8 (no-heart tables reset on a new day, `vox_plaza_dawn` prunes tables older than 2 days, meal at the bed never builds a ring),
   R9 (`place_refresh` re-checks the seat cell), R10 (the keeper's stall seat ignores crowding), attend.rs doc of the guard check.
8. Cost: town bench 1x200 gather mean +1.6 % instr, plaza gather +2.8 % (the probe + commit scans twice); 4x50 unchanged; fight table identical.
9. Not done: R7 (queue cells in `taken`), the garrison outer order, (x, z)-keyed `taken`, F12 prune of matches.
