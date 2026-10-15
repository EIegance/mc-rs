## D-pending: Different trees / ponds between the original single-player and the sandbox = chunk LOAD ORDER (not a population bug)

**Report (play-test 2026-10-15).** Seed 570934497, spot 895 / -255 (chunk 55,-16, Forest), the original 1.6.4 single-player
(MultiMC "Vanillia 1.6.4", save `seed test`) vs the Rust sandbox (`run/sandbox/saves/seed test`): same terrain, other trees,
slightly other ponds, "more apparent in oak forests".

**Saves compared** (copied read-only; both level.dat seed 570934497; biome arrays identical in all 365 compared chunks).
614 chunks populated in both worlds, block for block: tree blocks (log / leaves) 26 715 differ (window 50..60 x -20..-12:
5 230), ground / ore veins 41 244, ponds and lakes (water / ice) 4 457, plants 1 539, lava flow state 16 981 and snow
layers 7 863 (those two partly just the time of the saves: 15 985 vs 5 460 ticks), mineshaft blocks 371. Tree trunks mostly
agree (1 270 of 1 428 / 1 395 trunk bases), the leaf shapes and a tenth of the trees do not; chunk 55,-16 itself has 187 other
blocks, its neighbours 50-400 each. 195 chunks the original populated at its fringe the sandbox did not (different view set).

**Cause: order.** `populateChunk` seeds from the chunk position, so a chunk's own features are order independent, but they
spill into the +x / +z neighbour, see what is already there (trees refuse spots and take their leaves from air only), and
the big oak generator keeps per-biome state for the JVM's life (D31). So WHICH chunk is loaded when decides.
- Test 1 (GCP, original server, suites `worldpopvan` / `worldpopring`, `ServerProbe` mode `popworld`, `PopOrderProbe.java`):
  seed 570934497, spawn area, then a player at chunk (42,-16) moving to (56,-16), view 8, chunks loaded (a) in `ChunkMap`
  order, (b) in the sandbox's old ring order. The port loading the same lists: **1152 / 1152 saved chunks byte-identical
  in both orders** (`oracle_population_order`). The ORIGINAL's two worlds differ from each other: 293 of 1152 chunks,
  178 327 blocks (leaves -> air 65 921, air -> leaves 41 912, logs 4 815 / 4 576 ...; chunk 55,-16: 187). So the port
  populates right; the order alone makes the other trees.
- Test 2: the integrated server loads through `ChunkMap` (whole view square x outer / z inner on `addPlayer`, the entering
  chunks the same way in `movePlayer` after 8 blocks of drift), view distance 10 (the original's F3 shows 441 = 21 x 21;
  the sandbox: 17 x 17). The sandbox loaded Chebyshev rings nearest first, view 8: another order and another set.

**Fix (small, order only).** `mc_core::view_order::ViewTracker` (= `addPlayer` / `movePlayer` without the world; test
`view_tracker_is_the_vanilla_order` proves it yields the golden's vanilla list); the sandbox's `simulate_world` queues what it
returns and loads two per tick (six while the area is empty) in that order, view radius 10 in every dimension; the camera's
own chunk jumps the queue after a teleport (deviation: vanilla loads the entering area within the tick).
**Left (not vanilla yet):** no chunk unloading / reload (vanilla drops chunks outside the view, which changes when a
fringe chunk's neighbours "exist"), `world_load.rs` preloads rings for a saved world, vanilla loads the spawn area
every session, other loads (mob / fluid / entity code touching unloaded chunks) are not modelled, and big oak state across
worlds in one JVM (vanilla single-player keeps it from earlier worlds of the session; the sandbox starts fresh per process).
The real fix is the planned integrated-server slice. Existing saves keep the trees they already have.
