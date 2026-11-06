## D-pending: SRV-FARM lossless path search memo (core, no setting)

**What.** `World::find_path` (`world/ai.rs`) reuses a finished search while its inputs are equal and the blocks it read are
unchanged (`world/ai/path_memo.rs`). Core code like SP12: output, Random draws, `vec3_pool`, packets, loaded chunks identical, so no
registry row. `world.path_memo.enabled = false` (probe flag `--no-path-memo`) is the A/B switch.

**Why it is lossless.** `find_path` draws no Random, makes no pool vector and writes nothing; its only side effect is the chunk load of
its window, which still runs before the memo is asked. The result is a function of (start cell, target cell, search box, 3 flags,
range, fall limit) = `MemoKey`, and of the block ids / metadata it reads. Reads are recorded per evaluation of `getBlockingType`
(box plus one block above / below for the other half of a door) as 16-block sections.

**Invalidation.** `Section` got a content stamp `(uid, writes)`: `uid` unique per section object (new, clone), `writes` bumped by
`set_block`, `set_metadata`, the recount. Every block change goes through those (`Chunk::set_block`, `World::set_block*`); light arrays
do not count. An entry is valid only while every recorded section is present with the same stamp: a block placed or broken, a door
toggled, a chunk unloaded and reloaded (new sections) make it stale, the next search runs for real. Release of mobs is seamless.

**Never stored:** a search that read the entity's own cell (rails) or `is_in_lava(entity)`, loaded a chunk, read outside y 0..255,
touched more than 192 sections, or ran in a world with non-vanilla rows. **Stored on the second search of a key** (the first only notes
it), so mobs chasing a moving target do not fill the table; 2048 slots, cleared when full. Returned paths are clones.

**Decisions (mine, nothing in the spec).** No setting (lossless). Section granularity of the stamp (not chunk): a block change next to a
farm in another section / chunk does not invalidate. Not done: sight memo (`mob_can_see_cached` already caches per tick, 0.5 % of the
farm tick), spatial grid for the crowd push (see below).

**Measured (Windows probe, thread cycles, 600 ticks, 3 interleaved rounds, `--digest` equal on and off in every scene).**
hall (21x21 sealed hall, 100 mobs, player behind a slit): 2.23 -> 1.30 ms/tick (-42 %), 10613 searches, 9869 hits.
farm (120 mobs in a sealed 3x3): 1.55 -> 1.48 ms (noise level), push-away 12.5 % of the tick, find_path ~1 %.
sealed (1 zombie, 7x7 room): 0.78 -> 0.75 ms, 223 of 231 searches hit. busy / busy 40 chasers / DMD 60: equal within noise.

**A behaviour-changing "dormant mobs" option (SPX, default off, not built).** Would skip the whole `serverTickAi` of a mob that
cannot reach its target (path closest == start for N searches) for some ticks. In the farm scene that is the goal selector (3-5 %), the
target goals (2.7 %) and the AI-driven part of `living_mob_tick` (~11 % in total); the push (12.5 %) and movement stay. It changes Random
draws and when a released mob reacts, so not lossless. Gain in a sealed 3x3: ~10-15 % of a tick; in a large sealed hall the memo already
removes the search cost.

**Open.** Crowd push scan (`entities_in_box_scan`, 10 % of the farm tick): in a crammed cell most entries overlap the box, so a grid
removes only the non-overlapping visits (est. <= 4 % of the tick); not built.
