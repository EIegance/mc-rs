# TICKING-SET-DESIGN - SP3-TICKSET: the chunk sets without the map (design, 2026-11-10)

Design of item 7 of `docs/extensions/perf/SERVER-PLAN-3.md` (SP3-TICKSET). Core change: behaviour-identical, no setting.
Written from the code (`crates/mc-core/src/world/tick.rs`, `world/spawner.rs`, `crates/mc-jvm/src/hash_map.rs`) and the
decompiled reference; no profiling run. A builder implements it after the slices of section 9.

**One-line summary.** Stop building the two `JavaHashMap`s every tick. Their iteration order is a pure function of
(player centres, radius, table capacity) plus, inside the tree bins, of this tick's identity hashes. Cache the
identity-free part (the "plan"), draw the identities as now, and rebuild only the tree bins with a compact exact copy of
JDK 8's tree-bin code. The spawner's order is built lazily, so a tick where every mob category is at its cap never builds it.

**Correction to the plan text.** The plan says "rebuild only the treeified bins". At radius 7 / 8 the tree bins hold
75-100 % of the keys (section 3), so skipping the list bins alone saves little. The gain comes from three things: the map is
gone (no `clear`, no node arena, no `take_chain` / `treeify` allocations, no chain walks); the tree build is cheaper per
node; and the spawn set's order is lazy.

## 1. Vanilla behaviour and the port's model

| vanilla 1.6.4 (reference names) | port | what it does |
|---|---|---|
| `World.purgeTickingChunks` (`reference/src/client/net/minecraft/world/World.java:2037`; MCP `setActivePlayerChunksAndCheckLight`) | `World::tick_chunks` (`world/tick.rs:276`), `fill_ticking_set` (:117) | `tickingChunks.clear()`, then for each player in list order, `for dx in -7..=7 { for dz in -7..=7 { add(new ChunkPos(cx+dx, cz+dz)) } }`; then the iteration drives `World.random`, the LCG and chunk loads per chunk |
| `NaturalSpawner.tick` (`mobSpawningChunks`, `HashMap<ChunkPos, Boolean>`, NaturalSpawner.java:22-52) | `natural_spawner_tick` (`world/spawner.rs:210`), `fill_spawn_set` (tick.rs:142) | radius 8: inner cell `put(pos, false)`, edge-ring cell `put(pos, true)` if absent; iterated once per category that passes its cap |
| `ClientWorld.tickChunks` | `client_tick_chunks` (tick.rs:432) | same set, plain `insert`, radius 7 |

- `ChunkPos.hashCode()` is `x ^ z` and the class is not `Comparable`. Equal hashes in a tree bin are ordered by
  `tieBreakOrder` = `identityHashCode(a) <= identityHashCode(b) ? left : right`.
- **The port's identity model** (`IdentityHashes`, tick.rs:51): one xorshift draw per cell, in cell order (x-major), for
  every cell, duplicates included. The ticking set and the spawner have separate streams (`identities`, `spawn_identities`).
  Tests replace the stream with the oracle's recorded values by position (`identity_override`, `spawn_identity_override`;
  the ticking one panics on a missing cell, the spawn one uses `unwrap_or(0)`). HotSpot's real values are not reproducible,
  so **this model is the reference the new code must match**, together with the oracle suites that supply overrides.
- **What exists today** (944fdd00f): a bitmap (`ChunkSeen`) skips repeated cells and `insert_absent` adds first-seen ones.
  The test `bitmap_fill_equals_plain_fill` (tick.rs:810) proves that this equals the plain `insert`s. Both maps are
  `clear()`ed each tick, which keeps the table, so **the capacity is persistent state**: it only grows.
- Consumers: `tick_chunks` (`key_list()` loop), `ticking_chunk_order()`, `client_tick_chunks`; the spawner's per-category loop
  (spawner.rs:266), `natural_spawner_deep_pass` (:335, DEEP-CAP), `spawner_chunk_counts` (:137) and `mem_counts`
  (`chunk_cache.rs:35`). Nobody looks keys up. They only need **the length, the order, and the edge value** of each key.

## 2. The structural lemma

Notation: `K = k1..kn` is the list of first occurrences in cell order (what `insert_absent` receives). `C` is the table
capacity at the start of the fill (`C > 0`). `b(k) = spread(x ^ z) & (C - 1)`, where `spread(h) = h ^ (h >>> 16)`.

**Lemma.** Suppose `n <= 3C/4`, and either `C >= 64` or no bucket receives more than 8 keys. Then the fill does no
resize, and the iteration order is the concatenation, over buckets in ascending order, of:
- **a list bin** (`m <= 8` keys): its keys in insertion order;
- **a tree bin** (`m >= 9`): the `next` chain of `TreeBin::treeify(first 9 in insertion order)` followed by
  `putTreeVal` of the rest in insertion order (with `UNIQUE`, so there are no equality searches).

*Proof.* `Inner::insert` (hash_map.rs:408) resizes in only two cases. The first is `size > threshold` after an insert, and
`n <= 3C/4 = threshold` rules it out. The second is a chain reaching 9 nodes while `C < 64` (`treeifyBin`), which the
second condition rules out. With the table fixed, a key's bucket is fixed, and the buckets are independent (an insert
touches only `table[b(k)]`). A list bin appends at its tail. The insert that sees `chain_before >= 8` (the 9th) appends,
then calls `treeify` on the 9-node chain in chain order, which is insertion order. Every later key of that bucket goes to
`TreeBin::put::<true>`. Nothing is removed, so there is no untreeify. `Iter` (:617) walks the slots in ascending order, and
each slot's chain from its head (tree: `first`, which is the root after `move_root_to_front`). ∎

**Corollary (what can be cached).** The following depend only on `(centres, r, C)`, not on identities: `K`, every key's
bucket, which bins are trees, the order of list bins and of the bins themselves, the spawn value of each key, and whether
the lemma's precondition holds. Only the order inside tree bins depends on identities. Identities are fresh every tick
(the stream advances by `N = P * (2r+1)^2` per fill), so tree bins must be rebuilt every tick.

**Spawn values.** The final value of a key is `false` if any occurrence of it is an inner cell, else `true`. *Proof:* an
inner `put(false)` always overwrites, and an edge `put(true)` runs only when the key is absent, so `true` survives only if
every occurrence is an edge cell. Re-putting an existing key never changes the structure (`putVal` returns early and
`putTreeVal` returns the found node), so the order is that of `K`. The existing bitmap test already relies on this.

## 3. How big the tree bins are (computed, `spread` and capacity as the map has them)

| layout | ticking set: K / C / tree bins / keys in trees | spawn set (r 8): K / C / trees / in trees |
|---|---|---|
| 1 player at (0,0) | 225 / 512 / 8 / 225 (max bin 29) | 289 / 512 / 8 / 257 |
| 1 player at (-20,17) | 225 / 512 / 16 / 171 | 289 / 512 / 16 / 203 |
| 1 player at (100,-300) | 225 / 512 / 4 / 48 | 289 / 512 / 16 / 169 |
| 12 players within +-20 chunks | 1 703 / 4 096 / 32 / 1 703 (max 65) | 2 009 / 4 096 / 32 / 2 009 |
| 32 players within +-20 | 2 419 / 4 096 / 32 / 2 419 (max 93) | 2 671 / 4 096 / 32 / 2 671 |
| 32 players within +-400 | 7 200 / 16 384 / 282 / 6 559 | 9 248 / 16 384 / 314 / 8 645 |

So the per-tick cost that must remain is about one tree insert per key. The design makes that insert cheap and removes
everything else.

## 4. The design

### 4.1 `mc_jvm::IdentityTreeOrder` (new, `crates/mc-jvm/src/tree_order.rs`)

This is an exact copy of the JDK 8 tree-bin algorithm for one bucket of distinct, non-`Comparable` keys. Each key is
reduced to `(hash: i32 /* spread hash */, id: i32 /* identity */)`.

- `build(&mut self, members: &[(i32, i32)], out: &mut Vec<u32>)` writes member indices in `next`-chain order.
- Members 0..9 go through `treeify`: they are inserted in order and stay linked in insertion order, `balanceInsertion`
  runs after each, and `moveRootToFront` runs once at the end.
- Each later member goes through `putTreeVal`: descend from the root, link the new node into the chain right after its
  tree parent (`xp.next = x; x.prev = xp; xpn.prev = x`), then `moveRootToFront(balanceInsertion(root, x))`.
- Descent rule, the same in both phases: `ph > h` goes left, `ph < h` goes right (signed `i32`). With equal hashes,
  `id_new <= id_node` goes left, else right. Equal identities therefore go left, as `tieBreakOrder` returns -1 on `<=`.
- `balanceInsertion`, `rotateLeft` and `rotateRight` are transliterated from `TreeBin` (hash_map.rs:887-1013), not
  re-derived.
- Arena: `Vec<Node { hash, id, parent, left, right, prev, next: u32 (NIL = u32::MAX), red: bool }>` (about 32 B per node,
  against about 100 B for `TNode<ChunkPos, ()>` with `Option<usize>` links). It is cleared and reused, never freed. The
  root is tracked directly, so there is no `root()` walk.
- Why a copy rather than reusing `TreeBin`: `TreeBin` is generic, allocates per bin, and carries `Option<V>` and the key.
  The general map (NBT, redstone, scheduled ticks) stays on `TreeBin`, unchanged. The copy is pinned to `TreeBin` by the
  differential test in 8.1. If the builder's microbench (8.6) shows `TreeBin` with a reusable arena to be within about 20 %,
  use that instead and drop the copy: less code to keep in sync.

### 4.2 `ChunkSet` (new, `crates/mc-core/src/world/chunk_set.rs`)

One instance replaces each map. `World.ticking_chunks: JavaHashMap<(), ChunkPos>` becomes `ticking: ChunkSet`, and
`World.spawn_chunks: JavaHashMap<bool, ChunkPos>` becomes `spawn_set: ChunkSet`.

```text
ChunkSet {
    cap: usize,               // the emulated table capacity (0 = never filled); only grows, as with clear() + fill
    plan: Plan,               // cached, valid for (centres, r, cap)
    ids: Vec<i32>,            // this fill's identity per cell (N), drawn in cell order
    order: Vec<ChunkPos>,     // iteration order of the last fill (identity = first occurrence's), plus edge: Vec<bool> for the spawner
    order_ready: bool,        // false = still to build from plan + ids (lazy spawn order)
    tree: IdentityTreeOrder,  // scratch
    scratch: bitmaps, sort buffer, member buffer (all reused)
}
Plan {
    centres: Vec<(i32, i32)>, r: i32, cap: usize,   // the cache key
    admissible: bool,                               // the lemma's precondition
    keys: Vec<PlanKey { x, z, cell: u32, hash: i32 /* spread */, edge: bool }>,   // grouped by bucket ascending, insertion order inside
    segs: Vec<Seg>,                                 // Fixed(range)  (merged runs of list bins)  |  Tree(range)
    inner_count / edge_count,                       // for len() and spawner_chunk_counts() without the order
}
```

**`fill(centres, r, identity: impl FnMut(i32, i32) -> i32)`**, once per tick:

1. **Plan**: if `(centres, r, cap) != plan key`, rebuild the plan:
   - Dedupe the cells in cell order: the `ChunkSeen` bitmap (reused buffer), or a `HashMap<(i32,i32), ()>` when the
     bounding box exceeds 2^18 chunks. This is membership only, so it is never observable. Record the cell index of each
     first occurrence.
   - Spawn mode: a second bitmap marks the interior cells (`|dx|, |dz| <= r-1`) of every square; `edge = !interior`.
   - `hash = spread(x ^ z)`, `bucket = hash & (cap-1)`. Sort the packed keys `(bucket << 32) | seq` (seq is unique, so the
     sort is stable). This costs O(K log K) whatever `cap` is, which matters because a capacity once grown to 16 384 is
     kept for a single player afterwards.
   - Split into segments: a bucket with 9 or more keys becomes `Tree`, and the others are merged into `Fixed` runs.
   - `admissible = K == 0 || (cap > 0 && K <= cap*3/4 && (cap >= 64 || max_bucket <= 8))`.
2. **Identities**: call `identity(x, z)` for all N cells in cell order into `ids`, exactly as `fill_ticking_set` does. This
   is the same number of `next()` calls in the same order. Overrides are looked up per cell as now, including the panic
   for a missing ticking cell.
3. **Fast path** (`admissible`): `order_ready = false`. The ticking set calls `ensure_order()` at once; the spawner calls it
   only when a category reaches its spawn loop. `ensure_order()` walks `segs`. A `Fixed` segment pushes its keys with
   `identity = ids[cell]`. A `Tree` segment runs `tree.build(&[(hash, ids[cell])...])` and pushes in chain order.
4. **Fallback** (`!admissible`, a tick whose fill resizes the table): build the reference map the old way, as
   `JavaHashMap::new()` if `cap == 0` else `with_table_size(cap)` (the same table as a `clear()`ed map, hash_map.rs:185),
   and `insert_absent` K in order with `ids[cell]`. `order` is the map's `key_list()` (plus values), and
   `cap = map.capacity()`. The map is dropped. Since `cap` changed, the next tick rebuilds the plan and is admissible again.
   Fallbacks happen only on the first fill (`cap == 0`) and when a fill outgrows every earlier one: at most about log2 of the
   peak, per world lifetime.

**Consumers.**
- `tick_chunks`: `self.ticking.fill(..)`; `let order = mem::take(&mut self.ticking.order)`; loop over it; put it back.
  This is the same as the `key_list()` clone of today, without the allocation.
- `ticking_chunk_order()`: reads `order`.
- Spawner: `len()` = K and the edge counts come from the plan (order-free). The per-category loop calls `ensure_order()`
  on first use, then iterates the `(pos, edge)` pairs. The DEEP-CAP pass forces the order.
- `client_tick_chunks`: uses `ticking` too (radius 7, the same model), so that no second copy of the map logic survives.

**Checked builds** (`cfg(debug_assertions)`): every fill also runs the fallback builder with the same `ids` and
`assert_eq!`s the order, the identities, the values and the resulting capacity. The spawn order is forced in checked builds.
Every oracle suite and test that runs under `--profile checked` then cross-checks the fast path for free.

**Reference switch**: `World::set_chunk_set_reference(bool)` (doc-hidden, tests and `perf_probe`) makes every fill run the
literal old code: `fill_ticking_set` / `fill_spawn_set` into a persistent `JavaHashMap`, `clear()`ed each tick. The old
functions stay in the tree for this and for the unit tests.

## 5. What changes when players move

| event | effect |
|---|---|
| a player moves within its chunk | nothing: the plan is a hit; draws and tree builds as every tick |
| a player crosses a chunk border, teleports, changes dimension | the centres differ, so the plan is rebuilt this tick (O(N + K log K)) |
| join, leave, reorder of the player list | the centres sequence differs: plan rebuilt (order depends on list order through first occurrences) |
| `simulation-distance` changed live | `r` differs: plan rebuilt |
| the set outgrows the table (more players than ever, or the first fill) | fallback tick, `cap` grows, plan rebuilt next tick |
| players far apart (box > 2^18) | the dedupe uses a hash set, otherwise the same (today this case also skips the bitmap) |
| no players | K = 0: empty order, no draws (N = 0), `cap` untouched |

There are no partial or incremental plan updates. A rebuild is linear in N, and with 32 moving bots the plan changes every
2-3 ticks anyway, so incremental bookkeeping would cost more than it saves.

## 6. Proof sketch: identical order and identical draws

1. **Identity streams.** `fill_ticking_set` calls `identity(x, z)` once per cell in the loop order `player > dx > dz`,
   before and regardless of the bitmap test, and calls nothing else. Step 2 calls the same function the same N times in the
   same order. So the `IdentityHashes` state after the fill is equal, and so is the identity of every first occurrence
   (`ids[cell]`).
2. **Keys and order.** Old = `insert_absent` of K into a map with capacity C (equal to the plain fill by
   `bitmap_fill_equals_plain_fill`). In the admissible case, the lemma decomposes that order into ascending buckets. The plan
   reproduces the bucket grouping (a stable sort by bucket), the list bins (insertion order) and the tree / list split
   (count >= 9). `IdentityTreeOrder` reproduces each tree bin's chain because it executes the same operations as `TreeBin`
   on the same `(hash, identity)` sequence. Its comparisons only read `hash` and `identity` (`compare_to` is `None` for
   `ChunkPos`; `UNIQUE` skips `java_equals`). In the non-admissible case the old code is run. The cache is sound because
   everything in the plan is a function of its key (corollary of section 2). `cap` evolves as the old map's capacity did:
   unchanged on admissible fills (no resize, by the lemma) and copied from the reference map on fallbacks.
3. **Spawn values** equal by the proof in section 2. `len()` = K in both.
4. **`World.random`, the LCG, chunk loads, block changes, packets.** The fills draw nothing from them. Everything after the
   fill consumes the order (and the values) only: the light check before the loop draws the same values, then each chunk in
   the same order runs the same code. Laziness in the spawner moves only pure computation: the identities were drawn at fill
   time. Category cap checks read `len()` and the mob counts, both unchanged, so the same categories reach the loop, which
   sees the same order.
5. **Overrides** (oracle suites): `identity` is the override lookup, so the same argument applies with a constant stream.

## 7. Risks and pitfalls for the builder

- The tree must be `treeify` for the first 9 (chain = insertion order, one `moveRootToFront` at the end), not 9 `put`s.
  The shapes agree but the chain does not.
- Ties: `<=` sends an equal identity left in both phases. The tests must use small identity ranges so that this path runs often.
- Use signed `i32` hash comparisons (`spread` of a negative `x ^ z` is negative; the bucket is `hash as u32 & (cap-1)`).
- `cap` starts at 0. `with_table_size(0)` asserts, so use `new()`.
- Keep `IdentityHashes::next`'s `0 -> 0xBAD` mapping: the draws go through the same function.
- The DEEP-CAP pass and `client_tick_chunks` must not keep a stale `order` from the other mode: each `ChunkSet` has one owner.
- Do not hand out the order of a fill whose spawn order was never built: `iter()` must go through `ensure_order()`.

## 8. Differential tests

1. **`mc-jvm` `tree_order_equals_tree_bin`**: 200 000 random member lists of length 9-400. Hashes: one value, 2-4 values, or
   random values filtered so that `spread & 63` is constant (one bucket of a 64-table). Identities from `0..4`, `0..1000` and
   the full range. For each: a `JavaHashMap` (with_table_size(64), test key type with that hash and identity) filled with
   `insert_absent`, versus `IdentityTreeOrder::build`. Assert equal key order.
2. **`mc-core` `chunk_set_equals_plain_fill`** (next to `bitmap_fill_equals_plain_fill`): 1 000 random walks of 60 ticks.
   0-40 players; each tick each player stays (80 %), steps one chunk (15 %) or teleports (5 %); joins, leaves, swaps;
   radius in {1, 2, 3, 7, 8, 12}, changed mid-walk; spreads 2 / 20 / 400 / 100 000 (the hash-set dedupe); negative and large
   coordinates. Both modes (ticking, spawn). Identity sources: the xorshift stream, a pure `f(x, z)` (override-like), and
   `f(x, z) % 4` (ties). Each tick compare `(x, z, identity, value)` in order, `len`, the edge counts and `cap`. After the
   walk compare the next identity draw of both streams (equal draw counts). Also assert that both admissible and fallback
   ticks occurred.
3. **World-level `ticking_set_reference_equals_fast`** (`mc-core/tests/`): two sandbox worlds from one seed, one with
   `set_chunk_set_reference(true)`. Spawning on, rain plus thunder forced for part of the run (lightning and snow draws),
   3 000 ticks, 1-16 scripted players walking, joining and teleporting. Per tick: `World.random` seed,
   `random_tick_lcg`, `ticking_chunk_order()`, the spawn order and values, the entity count and order, a hash of block
   changes.
4. **Checked-build cross-check** (4.2) during the whole `testpar.py --profile checked` run, including the oracle
   ticking-order suites that set `identity_override` (`oracle_ticks.rs:1266`, `:1462`, `tests/common/{nether,dims,d164}.rs`).
5. **`perf_probe --digest`**: identical `digest.txt` for every phase (idle gen fly back save busy savebusy tnt crowd edit farm
   sealed hall convoy forest field) between main and the branch. Add one probe note: the count of fills that were cache
   hits, fallbacks, and lazy spawn orders never built (it shows the laziness at work in `busy`).
6. **Microbench** (`#[ignore]` test, run on the VM): ns per fill for the section 3 layouts, old against new, split into plan
   / draws / trees. It decides 4.1's copy-or-reuse question before the World wiring.

## 9. Slices

| slice | content | size |
|---|---|---|
| TS-1 | `mc_jvm::IdentityTreeOrder` + test 8.1 + microbench 8.6 (tree part) | S-M |
| TS-2 | `ChunkSet` (plan, draws, fast path, fallback, lazy spawn order, checked cross-check, reference switch), the World fields and every consumer of section 1, tests 8.2 and 8.3 | M |
| TS-3 | verification and measurement: `testpar.py --profile checked` and `release`, `perf_probe --digest` all phases, `remote.py perf --vm gcp --rev main --rev <branch> --rounds 5 --phases busy crowd farm field`, `perf_serve.py vm --vm gcp --bots 12` and `--bots 32`; land only if the 2-3 % rule holds | S |

TS-1 and TS-2 make one builder slice (two commits). TS-3 is the coordinator's land.

## 10. Expected savings (estimate; TS-3 measures)

Today: ticking-set rebuild 3.3 % of `busy` (after 944fdd00f), 4.7 % of the 32-bot soak. Per key, today's fill pays a hash
and index, a chain walk to the tail, and for each new tree bin `take_chain` (9 `swap_remove`s with chain re-pointing) plus
about 8 allocations. Every tick it also pays `clear()` (a table fill of C slots, tree frees), a tree insert on about 100-byte
nodes, `key_list()` and the spawner's per-category `collect`.

The new fill pays N xorshift draws, and per key either a push or a compact tree insert. Plan rebuilds cost N bitmap steps
plus a sort of K, and happen only on movement.

- `busy` (1 player, standing): about 30 % of today's cost when the spawn order is needed, about 15 % on ticks where every
  category is capped. Expected **+2..2.8 %** tick-thread instructions (the plan guessed +1.5 %).
- 32 bots (moving, plan rebuilt every 2-3 ticks, about 5 000 tree keys per tick): about 30-35 % remains. Expected **+3..3.5 %**.
- `fly`, `farm`, single player: the same per-player saving, a smaller share.

The risk to these numbers: if most of today's 3.3 % is the red-black inserts themselves, and the compact copy is only about
2x faster, `busy` gains about +1.5 %. The microbench in TS-1 tells before TS-2 is written. Below the 2-3 % rule the branch
stays parked ("don't land what isn't good").

## 11. Not in this design

- **Reusing the tree orders across ticks.** This needs identities that are a pure function of `(x, z)`. That changes our
  output (not vanilla's, whose values are arbitrary), so it would be an SPX row and a user decision. It would remove nearly
  the whole remaining cost. Not proposed here.
- **Incremental plan updates on movement** (section 5): not worth their bookkeeping.
- **Jumping the xorshift ahead instead of drawing N values**: possible (it is linear over GF(2)), but the identities of the
  tree keys are needed anyway, and the draws cost about 1 ns each.
