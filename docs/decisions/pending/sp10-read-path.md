## D-pending: SP10 - World read path (get_block / metadata / light) without changing a value

**What.** Three behaviour-identical changes to the hot reads (`crates/mc-core/src/world.rs`, `world/chunk_lookup.rs`):
1. `get_block`, `get_block_metadata` and `get_light` are now a small `#[inline]` body that answers a coordinate in range
   whose chunk is in the slot cache (`ChunkLookup::get_cached`), and call an out-of-line `*_slow` (the old body, unchanged)
   for everything else (out of range, cache miss, unloaded, empty-for-missing, assumed-loaded panic, loading).
   `perf annotate` of the old `get_block` showed about a fifth of its samples in the prologue / epilogue (six callee-saved
   pushes for the slow path) before the one real cost, the block byte load (about 16 %, a cache miss).
2. `ChunkLookup` slot cache 8 x 8 -> 16 x 16 chunks (256 slots), and a slot also remembers that a chunk is **absent**
   (`absent` flag). Valid as long as a present slot: every `insert` / `remove` clears all slots, and `Deref` is read-only.
3. `find_light` for a cell with local x and z in 1..15 resolves its chunk once (`find_light_in`): the sky test, the block and
   the six neighbour lights read the same values through `light_in` (the chunk part of `get_light`, shared). Other cells use
   `find_light_generic` (the old body). Checked builds assert the fast result against the generic one on every call.

**Why.** Profile (crowd = exploring): `get_block` 10-12 %, `get_light` 6-7 %; busy: `get_block` 5 %, `ChunkLookup::fill` 4-6 %.

**Alternatives.** A per-call held chunk pointer in `VeinFeature::place` (rejected: `set_block_with_metadata` can load chunks, so
the pointer would need a generation check on every write); a 32 x 32 window (1024 slots): measured the same as 256 (busy +0.4 %,
crowd -0.2 %), so the smaller table stays; flattening `Section` into fixed arrays (touches the pub `Vec` fields and loaded
lengths; not needed).

**Evidence.** Unit tests: `tests/read_path.rs` (40 000 random reads and loads / unloads against a plain chunk map, with and
without sky light, edges, out of world, out of range y, shared slots) and `chunk_lookup::tests`. Regression: `-p mc-server -p mc-core --no-doc` 1682 passed, 0 failed; clippy OK; mutants `tests/mutants/sp10.py` 11 killed,
8 survivors that cannot change a value (cache-slot state only affects speed, the checked-build assert, `>=` for `>` in a max, `x & 16` sends every cell to the generic path). Bench (`remote.py perf --rev 7279554d --rev <head>`, GCP, noisy because other jobs ran): CPU seconds of the tick thread
crowd 14.05 -> 13.60 (-3 %), busy 46.94 -> 44.28 (-6 %); quiet rounds of an earlier run: crowd mean 19.9 -> 18.8 ms (+5 %), busy
+-0. Real but small; the loaded-VM means swing by +-10 %.
