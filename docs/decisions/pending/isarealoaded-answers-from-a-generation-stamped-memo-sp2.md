## D-pending: isAreaLoaded answers from a generation-stamped memo (SP2)

**What.** `ChunkLookup` (mc-core `world/chunk_lookup.rs`) gets a `generation: u64` (starts at 1) bumped by `insert`,
`remove` and `invalidate_area_memo()` (called by `World::assume_loaded`), and a 512-entry direct-mapped memo of
`isAreaLoaded` answers keyed by the chunk range `(cx0, cz0, cx1, cz1)`. `World::is_area_loaded_box` keeps its y early
returns and then calls `ChunkLookup::area_loaded`, which returns the memo entry when the range and generation match,
else scans (x outer, z inner, first miss stops, `map || assumed_loaded`, exactly the old loop) and stores the answer,
`false` included. Debug (`checked`) builds recompute every hit and assert equality.

**Why.** The answer is a pure function of the chunk range and the loaded set (map + assumed-loaded set), so it is
identical as long as every change of that set bumps the generation. The loaded set changes only through `insert`/`remove`
(`ChunkLookup` derefs to `&HashMap` only) and `assume_loaded` (differential tests). Phosphor's two-entry chunk cache and
Lithium `util.chunk_access` are the models. SERVER_PERF.md SP2.

**Alternatives.** 16 entries: busy +1.7 %, crowd +2.8 % (thrash: ~2600 entities each ask their own +-32 box). Bumping
only when a key is really added/removed: more hits during population, but the brief says every insert/remove; mutants
on it would be equivalent. A memo in `World` instead of `ChunkLookup`: it would need its own invalidation hooks.

**Evidence.** GCP perf A/B (`remote.py perf`, 5 interleaved rounds, base 1348447b vs 875395e0): crowd mean 21.09 to
19.33 ms (+8.3 %), p95 +6.5 %; busy mean 16.29 to 16.10 ms (+1.1 %), p95 +3.7 % (busy is inside the noise on the mean).
Tests: 1666 passed, 0 failed (mc-server + mc-core, both profiles); new `chunk_lookup::tests::area_memo_equals_the_scan`
(100k random ops vs a plain set) and `tests/area_loaded_memo.rs`; clippy OK; mutants `tests/mutants/sp2.py` 11 killed,
5 survived (the redundant debug assert and four test-generator shape mutants: equivalent), 1 compile error.
