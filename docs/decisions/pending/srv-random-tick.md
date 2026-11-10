## D-pending: SRV-RANDOM-TICK - the random-tick loop and the leaf decay search, lossless (landed on branch, no setting)

**What.** Behaviour byte-identical (no setting: the same blocks get the same random ticks in the same order with the same draws), three cuts:
1. `World::random_tick_sections` (was inline in `tick_chunks`): vanilla's `getNeedsRandomTick` already skips a section before any draw, so the draws
   were not the lever. The chunk is now looked up once per run of sections up to the next tick that has to be made (a draw that hits a block that does
   not tick randomly changes nothing), the tick LCG lives in a local until then, and the id test is the block table's bit set (`block::ticks_randomly`)
   instead of `by_id(..).ticks_randomly` (a ~200-byte row per draw). After a tick the chunk is looked up again (a tick can change anything, or draw from
   the LCG); the section's count is not asked again mid-section (vanilla asks once).
2. `leaves_tick`: vanilla fills a 9 x 9 x 9 region (729 `get_block`) and spreads four passes over it, then reads only the centre cell. The centre is the
   length of the shortest log - leaves - ... - centre path (at most 4), which a search outwards from the centre through leaves finds reading only the
   cells it reaches and stopping at the first log (`decay_distance`). The 32^3 array is gone; the one thing a call kept for the next (the centre cell,
   read when the 11^3 area is not loaded) is `decay_center`. A centre that is not leaves gives 0 for a log, -1 otherwise, as the fill did.
3. `block::is_stairs` (bit set) for the `class == "StairsBlock"` string compare that `block_collisions_list` ran for every solid block it met (and 3 more
   sites). `block_collisions_list` already had its Vec pre-sized and skips air sections; nothing more to reuse there.

**Gate.** `random_tick_tests` (mc-core): old loop + old array search kept in the test as the reference, random forests (flags, logs, crops, cactus, saplings),
same blocks / World.random / LCG / entity count / stale centre after every tick; the loaded-area edge; the bit sets equal the rows for all 4096 ids.
`oracle_ticks`, `oracle_leaves` (mc-server) green. `perf_probe --digest` (packet stream, World.random, 15 x 15 chunk blocks + metadata, LCG) of the
`farm` and the new `forest` phase identical before / after (the digest line is printed per round by `remote.py perf`).

**Probe.** New phase `forest` (oak trees every 4 blocks over 96 x 96, every third trunk cut so its leaves carry the decay flag, player standing still,
no mobs); `--digest` now ends each phase with a `DIGEST` line and `perfbench.py` prints it.

**Numbers** (oracle VM, user-space tick-thread instructions, 2 rounds of 2000 ticks + 100 warm-up, A = cc49017a5, B = this branch; the digests are identical):

| phase | Minsn/tick A | B | gain | mean ms A | B |
|---|---|---|---|---|---|
| farm (120 mobs) | 8.858 | 7.513 | +15.2 % | 1.198 | 1.030 |
| forest (trees, cut trunks) | 5.617 | 4.665 | +16.9 % | 0.756 | 0.637 |

gcp wall time (3 rounds, load ~22): farm 2.82 -> 2.33 ms (+17 %), forest 1.91 -> 1.50 ms (+22 %).
