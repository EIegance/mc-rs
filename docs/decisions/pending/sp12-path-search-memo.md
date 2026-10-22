## D-pending: SP12 path search memo, pooled search buffers, array neighbours

**What.** `World::find_path` (crates/mc-core/src/world/ai.rs): (a) `getBlockingType(x,y,z)` is answered from a per-search memo
(`BlockMemo`: a dense window of columns around the target node, `range.ceil() + 3` each way, each column a chain of 16-high bands
made on demand, `i8` cells, cleared by dropping only the touched columns); outside the window (or y outside 0..256, or range >= 93)
the evaluation runs as before. (b) The `Search` (nodes, `by_hash`, heap, memo) lives in `World::path_search` and is taken out and put
back around `find_path`; a vector or map grown beyond 16384 entries is dropped at reset (clearing costs the capacity). (c) `neighbors`
returns `([usize; 4], count)`. `pathfinder_blocking_type` (pig riding) calls the unmemoised `blocking_type_raw`.

**The pool-counter argument (read against reference/ PathFinder).** 1.6.4's `PathFinder` makes plain `new PathNode` objects (no
pool, no counter); `getBlockingType` reads `world.getBlock`, `getRenderType`, `Block.canWalkThrough` (metadata reads, and
`DoorBlock.getCombinedMetadata`) and `entity.isInLava()` (`isMaterialInBB`: block reads only). None of them calls
`getVec3dPool()` or draws a `Random`; the port's callees (`get_block`, `get_block_metadata`, `door_combined_metadata`,
`contains_material`, `can_walk_through`) touch neither `vec3_pool` nor any random. The result depends only on (x, y, z), `bounds`, the
three flags, the blocks (constant during a search), the entity's own cell (rails) and shape / `lava_blind` (constant). The one side
effect `get_block` can have is loading a chunk (the port panics on a chunk the region did not load, `world.rs` `loaded_mut`, but a
world with a source would generate it, and populating changes blocks of loaded chunks): the memo is dropped whenever the loaded
chunk count changes between calls or during an evaluation, so a hit always equals a fresh evaluation.

**Alternatives.** A dense node-index cache over `by_hash` (tried; no measurable gain, removed). A cross-search cache of failed searches
(needs block-change stamps; not started). A second memo level per block (the box scan's cell outcome): the lookup costs about what
`get_block` does, so little to win.

**Evidence.** Unit test `sp12_tests::memo_search_equals_plain_search` (40 random worlds x 12 searches, stone, doors in 3 states,
trapdoors, rails, fences, gates, walls, water, lava, glass, plates; random flags, entity sizes, `lava_blind`, in-water, range
4..40, both entry points): path, `vec3_pool` and loaded chunks equal for plain / memo / reused memo; also green in the `checked`
profile (the `debug_assert` re-evaluates every hit). Bench `sp12_bench` (`--env SP12_BENCH=1`): memo vs plain +38 % on a world with
obstacles. Old code vs new, 400 searches on open ground (ranges 10..40), same total path nodes: 14.5 ms -> 9.8 ms (+48 %).
All 1006 mc-server / mc-core tests identical (release, aws). Probe `busy` / `crowd` (6 rounds, interleaved): -0.8 % / +0.2 % (they
barely path). Real soaks vary far more than the change (find_path share 2 %..59 % of the tick thread for the same code; 32 bots:
old 14 % of 69 cpu-s, new 49 % of 122 cpu-s in another episode), so no soak A/B number is claimed.

**Rows for docs/NOT_PORTED.md.** None.
