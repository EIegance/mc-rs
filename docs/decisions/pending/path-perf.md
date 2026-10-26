## D-pending: PATH-PERF lossless A* speed-up (World::find_path, crates/mc-core/src/world/ai.rs)

**What.** Same paths, same pop order, same chunk loads / pool counters as before; core code, no setting, no `perf-layer` gate
(like SP12, which it builds on: identical output, so "off = vanilla" holds by construction). On top of SP12's per-search memo:
(a) `getValidNode` of a cell is memoised per search and `up` (a cell is asked by up to 4 nodes; the answer is a node index);
(b) the node of a cell is found in the memo's band (`Cell::node`) instead of the hash map while the whole search stays inside the
memo window of at most 127 columns (range <= 60) and y 0..255; at the first node outside it, or when a chunk load drops the memo,
every node moves into `by_hash` (`leave_dense`) and the search goes on with the map; (c) heap entries carry their weight
(`HeapEntry`), `PathNode` is 32 bytes (hash and `to_target` dropped, `prev` a u32), the nearest-node distance is kept in a local;
(d) the box scan of `getBlockingType` skips blocks by a per-id class table (`scan_class`: pass / answer 0 / full evaluation, built
from the same rules); (e) `sqrt_f(d) < range` skips the root when d is clear of range^2 by a 1e-5 margin; (f) memo bands are
8 blocks high with the node / valid-node answers inside; buffers keep up to 131072 entries across searches (was 16384: a flood
of 8000+ nodes dropped and regrew its hash map every search).

**Why the node identity is safe.** `PathNode.makeHash` is lossy (only 8 bits of z, y & 0xFF, sign flags overlapping bits 15 / 31):
two cells collide only if x or z differ by a multiple of 128 or y by 256. A window of <= 127 columns and y in 0..255 cannot hold
two such cells, so there the cell is the identity. Outside it the hash map keeps vanilla's collisions (kept for ranges > 60).

**Tried, not kept.** 64-byte column records (chained or in a dense stamped array): slower than the 8/16-high bands (the dense
array touches cold lines per search); 4-high bands (-3 %); last-band cache (0); heap positions in their own array (0); 16-high
bands (8-high +3 %).

**Evidence.** Old pathfinder kept in `ai/path_ref.rs` (test only); `sp12_tests::memo_search_equals_plain_search` compares it with
the new one with and without the memo, reused memo: path, pop order, `vec3_pool`, loaded chunks, 40 random worlds x 12 searches,
ranges 4..70, entity / target heights 0..255, 28 block kinds (doors, trapdoors, rails, fences, water, lava, plants, ...).
`within_range_equals_the_root_test` checks (e) for d < 200000 and the f32 neighbours of range^2. perf_probe busy (oracle VM, 4
interleaved rounds): DMD level 60 14.20 -> 12.25 ms/tick (+13.8 %), 60 chasing mobs without DMD 7.00 -> 6.47 (+7.6 %), default
busy 1.77 -> 1.76 and crowd 19.4 -> 19.3 (noise).

**Open.** The flood still costs ~330 ns per popped node (memo cell lookups ~20 %, first-touch block scans ~19 %, heap ~11 %).
Further gains need caching across searches (failed floods repeat every few ticks): block-change stamps per chunk, not started.
