# PERF-8: chunk NBT write without allocation churn

- Keys: `NbtCompound` now stores `NbtKey` (static `&'static StaticKey` or owned `JString`). `nbt_key!("Blocks")` makes the key
  once per process (string + hashCode); `put_key` inserts it without allocating. `iter()`/`Debug`/`get_j` still hand out
  `&JString`, so no caller changed. hashCode / equals / compare are those of the characters (tree bins unaffected).
- Presizing: `JavaHashMap::with_expected_len(n)` / `NbtCompound::with_expected(n)` start with the table size the incremental
  growth reaches for `n` distinct keys (16 up to 12, then doubling at 3/4) and reserve the node arena. Used only for the fixed
  shapes of `Chunk::write_nbt` (Level 11, section 7, tick 6), which cannot hit a treeify resize (needs 9 colliding keys).
  Block entities only got static `id/x/y/z` keys (variable shapes are not presized).
- Gate: `chunk::write_nbt_equivalence` (300 random chunks, old writer kept as `write_nbt_reference` under cfg(test), bytes
  equal) plus a presized-vs-grown fuzz over n = 1..40 in random insertion orders.
- Bench (`autosave_bench ... profile`, radius 10 = 441 chunks, 4 interleaved A/B rounds): NBT tree build 170-200 ms ->
  104-112 ms, drop of the trees 87-96 -> 53-56 ms; encode and zlib unchanged. The example now runs on a 512 MB thread (the
  generation overflowed Windows' 1 MB main stack before, old and new alike).
