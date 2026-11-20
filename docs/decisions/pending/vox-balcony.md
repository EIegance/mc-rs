# VOX balcony (user 2026-11-19): villagers stuck on a fenced balcony

## Cause
Not the door list. `walk.rs` takes a long walk (target beyond the follow range 16) in steps: the best of 10 random standable cells within 14 blocks in the half
plane towards the target, scored by distance to the target. Upstairs in a house whose real door faces away from the work, the cell nearest the work is on the
balcony (or inside the east wall of a plain house). The path to it exists, the walker arrives, the next step is the same cell, the stuck ladder (sidestep 6
blocks, other side) stays in the same space, and `walk.giveup` (600) ends the walk; the job is retried 2400 ticks later from the same place. The way out (the
stair, the front door) is behind the walker, out of the half plane and out of the +-3 vertical window of the step candidates.

Vanilla `VillageCollection` also registers the balcony door (any wooden door; the sky count only decides which side is inside). That list and the vanilla
goals that read it (move indoors, move through village, restrict open door) are NOT changed: the walk is VOX's.

## Fix (`world/vox/detour.rs`, hooks in `walk.rs`)
When a walk has made no progress for a sixth of `walk.giveup` (stage 1 of the existing stuck ladder), the walker's cell is a dead end: a bounded breadth-first
search (2500 cells, +-40 blocks) over the cells a villager can walk (step up/down 1, wooden doors and fence gates open, never over a fence / wall / gate top, so
no jumping fences) finds the reached cell nearest to the target outside the dead ends and the way to it. That way becomes the walk's route (a waypoint every 8
cells, one path search each); the progress clock is held while the route runs, restarted at its end. Dead ends (4 blocks, +-2 vertically) stay in the walk and
get the not-standable penalty in `vox_step_score`, so no later step goes back to the balcony. Up to 3 detours per walk; a search that finds nothing closer (a
sealed room) changes nothing, the old give-up follows. A walk that is not stuck never reaches this code: its path searches are the old ones.

Decisions I made: dead-end radius 4 / 2; 3 detours per walk; a leg whose path search fails 5 times in a row ends the route (a failing search is retried after
the usual 20-tick back-off, one search can fail in mid-jump); no new setting (it is part of the VOX walk, which is the overhaul's; off with the overhaul).
Not done: a villager standing idle on the balcony without a walk (wandering) is not moved until its next walk gets stuck (up to 100 ticks); building a
"door is a way out only if its outside connects" flag into the village door list (the walk's search covers it).
A walker within 8 blocks of its target gets no detour (last approach, not a dead end of a long walk). The town bench's `EXPECTED_STATE` is re-recorded on
purpose (a stuck far walk now remembers its dead end). Tests: `world/vox/balcony_tests.rs` (before = detour off, six farmers; after; one farmer; on the balcony; a
plain house; a normal house no slower). Shots: `U:/mcwt/reports/vox-balcony-shots/`.
