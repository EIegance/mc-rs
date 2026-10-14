# PERF.md - where the port spends its time, and how it could run much faster without changing what it does

Status: study, 2026-10-13. Parity is the first rule (CLAUDE.md). Each optimisation below is judged by one question:
can it change the world, a `Random` draw, the tick order, a packet, a saved file or a pixel? The large speed-ups
belong to a separate, later **performance layer**. They are not built into the faithful core now. Two mechanical,
order-preserving fixes were found that make a large difference, and they are in the core already (section 5).

## 1. Method

**Probe.** `crates/mc-server/examples/perf_probe/` is built only with the feature `perf-probe`, which is off by
default, so `cargo test` and clippy never build it. It drives `Server` in-process through what a live `mc_serve`
does, minus the sockets:

```
cargo run --release -p mc-server --features perf-probe --example perf_probe -- [--profile] [--out DIR] [--fly N] [--busy N] [phases]
```

| phase | workload |
|---|---|
| `gen` | `start_with(3, Default, structures)`: the spawn search plus the 625-chunk spawn area, as a new `mc_serve` world does |
| `fly` | A creative player flies +x at 3 blocks per tick, 40 blocks up, for 400 ticks (the `worldfly` probe's motion). This covers about 1570 new chunks. Packets 13 go through `handle_incoming`. Chunks out of view unload to region files. |
| `back` | Teleport to spawn, 60 ticks, then the same flight again. The chunks now load from the region files. |
| `save` | `save_all_chunks` of the 866 loaded chunks (the 900-tick autosave / `save-all`) |
| `busy` | The spawn area at night (13800), difficulty 2, animals and monsters on, and 16 repeater clocks (4 repeaters at delay 4 each) 20 blocks above spawn, for 1200 ticks with a standing survival player. It ends with about 330 entities: 100 mobs, 200 items, bats and squid. |
| `savebusy` | `save_all_chunks` after `busy` (624 chunks) |

Every phase sends the players' outboxes through AES/CFB8 as `netio::Cfb8` does, then drops them.

**Clock.** Per-phase and per-tick CPU time is the main thread's `QueryThreadCycleTime` (TSC ticks while the thread
runs) divided by the TSC rate, which is 3.40 GHz on this machine. `GetThreadTimes` has a 15.6 ms granularity and
is not used.

**Profiler.** No admin rights means no ETW/WPR, and samply / cargo-flamegraph are not installed. So
`perf_probe/sampler.rs` is a small in-process sampler. A thread suspends the main thread every 1 ms, reads its
context, unwinds it with `RtlLookupFunctionEntry` / `RtlVirtualUnwind`, and resumes it. Nothing allocates while the
main thread is suspended. Each sample is weighted by the cycles the thread used since the previous sample, so time
spent waiting for a core is not counted. Symbols come from dbghelp and the release PDB (`debug = 1`), including
inlined frames. The output is `profile.txt` per phase (self, inclusive, hottest lines) and
`stacks-<phase>.txt` (collapsed stacks, which inferno / speedscope can read).

**Machine and reliability.** The machine has 32 logical cores and was shared with other agents' builds and tests
during every measurement. Its load was 18-96 % (recorded before and after each run in `run.txt`). TSC-based CPU time
excludes waiting, but not the slow-down from shared caches, SMT siblings and lower turbo clocks. The same binary
varied up to ±30 % between runs (busy: 8.8 s and 15.2 s). The A/B runs below are therefore interleaved (A B A B A B),
three per side, and reported as median [min-max]. A difference smaller than about 20 % is not significant here.
Differences of 3-17x are. Profile shares (percentages within one run) are more stable than absolute seconds.

## 2. Where the time goes (baseline: main at 0c47316)

Profile of one run (`--profile`, load 12-18 %), shown as inclusive shares of the phase's CPU cycles:

| phase | CPU | biggest inclusive shares |
|---|---|---|
| gen (625 chunks) | 5.1 s = 8.2 ms per chunk | population (`populate_neighbors`) 71 %: liquids placed and ticked at once (`LiquidFallFeature` -> `flowing_liquid_tick`) 24 %, ore veins 25 %, trees 21 %. Lighting (`update_light`) 26 %. Raw terrain (`OverworldGenerator::generate`) 19 %, of which noise (`ImprovedNoise::add`) is 14 % self. **The chunk `HashMap` (SipHash, 2-3 lookups per block access) is 35-40 % of all self time.** |
| fly (400 ticks) | 32.0 s = 80 ms per tick (median 9 ms, p90 256 ms, max 623 ms) | **pending ticks written on chunk unload (`chunk_root`) 36 %**. Chunk generation and population 32 %. zlib 13 % (chunk packets 8.5 %, region writes 4.7 %). Lighting 12 %. Entity ticks 5 %. |
| back (401 ticks) | 26.9 s (p99 797 ms, max 1518 ms) | **`chunk_root` 60 %**. Region read and NBT parse/clone 11 %. zlib 8 %. Allocator 13 %. |
| save (866 chunks) | 13.1 s = 15 ms per chunk | **`chunk_root` 91 %**: per chunk, every pending tick of the world (612 k after the flight) is copied into a `Vec` and then filtered. zlib 5 %. |
| busy (1200 ticks) | 21.5 s = 18 ms per tick (median 7.6 ms, max 1646 ms) | `chunk_root` on unloads 27 %. Random ticks 24 %. Scheduled ticks 22 % (the repeaters 19 %). Lighting 18 %. **`JavaHashMap::iter` 14 %**: `chunks_to_unload.keys().next()`, 100 times a tick, allocates one boxed iterator per hash bucket. Entity ticks 10 %. |

The 612 k pending ticks are vanilla behaviour. Population schedules liquid ticks near unloaded chunks, unloads save
them without removing them (`getPendingBlockUpdates(chunk, false)`), and at most 1000 a tick are dropped. The port
reproduces this (oracle_ticks), so the saving cost is real for any world someone explores.

### Top hot spots (baseline)

| # | hot spot | measured share | why |
|---|---|---|---|
| 1 | `World::chunk_root`: all pending ticks copied per saved chunk | save 91 %, back 60 %, fly 36 %, busy 27 % | O(ticks x chunks). 612 k ticks x 866 chunks for one `save-all`. Each unload tick (up to 100 chunks) repeats it. |
| 2 | Chunk map lookups: `HashMap<(i32,i32), Chunk>` with SipHash; `chunk_at` = `contains_key` + `loaded_mut` (`contains_key` + `get_mut`); `is_chunk_loaded_at` misses also probe `assumed_loaded` | 35-40 % of gen self time; most of `get_block` / `get_light` / `is_area_loaded` everywhere | Every block, light or height access hashes the position 2-3 times with SipHash-1-3. |
| 3 | Population: liquids ticked at once, veins, trees, each block set relighting | 71 % of gen, 24 % of fly | Order-dependent by nature (section 4). Per block it is mostly #2 and lighting. |
| 4 | Lighting (`update_light` / `find_light` / `get_light`) | gen 26 %, busy 18 %, fly 12 % | Every block set calls `check_light`. Each queue step costs 7-13 `get_light` / `get_block` calls, each a hash lookup. |
| 5 | zlib deflate (chunk packets, region writes) | fly 13 %, back 8 % | Level 6, the same zlib as Java's, so the bytes match. It runs on the tick thread. |
| 6 | `JavaHashMap::iter`: a `Box<dyn Iterator>` per bucket | busy 14 % | `chunks_to_unload.keys().next()` 100 times a tick on a large table. Tracker and NBT iteration pay the same. |
| 7 | Region load: `chunk_from_storage` clones the whole `Level` compound; NBT through `JavaHashMap<JString>` and the `mc_jvm` stream emulation | back 11 % | Allocation-heavy (allocator 13-17 % of back and busy). |
| 8 | `do_scheduled_ticks`: `ticks.iter().next()` + `remove` (two tree walks), and `ticks_this_tick.remove(0)` on a `Vec` (O(n^2) for 1000) | a few % in fly / busy | Mechanical. |
| 9 | Entity ticks clone the entity (`tick_entity_with`: the map keeps the old copy) | busy 10 %, fly 5 % | Semantically load-bearing (other entities see the old state during the tick). |

The network is small: 5.8 MB in the 400-tick flight, CFB8 0.12 s. The tracker (`entity_map_tick`) is 0.5-3 %.

## 3. Ranked candidate optimisations

Gain: measured, or estimated from the profile shares above. Verdict: **core** = purely mechanical and provably
order-preserving, so it can go into the faithful core now; **layer** = the later performance layer (feature flag or
trait, off for the oracle runs until proven).

| rank | optimisation | expected gain | parity risk and the constraints | proof | verdict |
|---|---|---|---|---|---|
| 1 | **Tick index for saves** (done, section 5): one pass over the ordered tick set builds per-chunk buckets. Each saved chunk takes its bucket, which is the same subsequence `write_nbt` would filter. | save 18.6x, back 2.9x, busy 2.6x, fly 1.4x (measured, 5.3) | None if the tick set does not change while the index is used. It does not (asserted in `checked`). Order within a bucket = ordered-set order. | unit test against the full-set path, incl. border margins and wrapping coordinates; region files of a full probe run byte-identical (2158 chunks); testpar | core (done) |
| 2 | **Allocation-free `JavaHashMap::iter`** (done): an iterator struct instead of a boxed iterator per bucket; the unload loop returns on an empty queue | most of the 14 % in busy; every JavaHashMap iteration (tracker, NBT write, wire update) | None: same bucket order, list order, tree `next` chain. | `oracle_hash_map` (order vs Java, tree bins, fuzz); testpar | core (done) |
| 3 | **Fast deterministic hasher** for `World.chunks`, `assumed_loaded`, `entity_sections`, `saved_chunks`, `ticks_at` (`BuildHasherDefault` of a 2 x i32 mix), plus `chunk_at` with 2 lookups instead of 3 | measured (experiment, 5.3): gen **2.3x**, fly 1.5x, busy 2x | No order risk. These maps use std's `RandomState`, so their iteration order is already random per run. Any observable dependence on it would already make the goldens flaky. The 4 iteration sites (`touch_saved_tags`, the sorted `save_all_chunks`, `check_block_entity_ticks`, the client's mesh/cull/spawner code) are order-independent. `chunk_map()` becomes a type alias, and the client signatures that name the type need it. | testpar both profiles; screens rust + diff 0.000 % (the client compiles against the alias) | core (next) |
| 4 | **Chunk-window accessors** for lighting and population: `update_light` resolves the up to 5 x 5 chunk window once (array of `&mut Chunk`) and reads sections directly; same for a feature's bounding box | 10-20 % of gen and busy on top of #3 | None if the window is exact. Positions outside the window or unloaded keep the current paths (`missing_chunk` panics, `chunk_at` generation). The light queue, its 32768 capacity checks and the `< 17` cut-off stay as they are. | testpar (oracle_ticks lighting, population, features); a light fuzz test (random edits, compare full light arrays against the scalar path) | core (after #3) |
| 5 | **Off-thread zlib** for chunk packets and region writes: compress in a worker pool and join before the bytes are needed (packet send at the end of the handler tick; region flush) | 8-13 % of fly / back wall time; scales with players | The bytes are a pure function of the input and the zlib build, so they are identical. The data to compress must be snapshotted at the vanilla moment (`write_chunk_data` at packet creation), so the join happens before anything else reads it. Never swap in zlib-ng / libdeflate: their output differs and the packets are byte-compared. | packet byte goldens (all oracle tests); determinism stress (section 6) | layer |
| 6 | **Speculative parallel terrain**: compute `OverworldGenerator::generate` (noise, surface, caves, ravines, biome bytes) for chunks about to be requested, on worker threads. `load_chunk` takes the precomputed `RawChunk` and still runs everything else in place and in order. | Raw terrain is 19 % of gen and 7 % of fly; with prefetch it leaves the tick almost entirely | `generate` is a pure function of (seed, cx, cz). Its noise buffers are scratch, the biome cache is a cache, and the carvers reseed per chunk. Order-dependent and kept on the tick thread: the structure scans (they **reseed `World.random`** via `grid_chunk` -> `world_random.set_seed`, so `World.random`'s state after a load depends on which chunk loaded last), `load_order` / `cascades`, `Chunk::from_blocks` + height map, population. | `worlddefault`, `worldlarge`, `oracle_population`, `oracle_features`, fly suites; determinism stress with 1 / N workers | layer |
| 7 | **SIMD noise** (`ImprovedNoise::add`, `PerlinNoise::get_region`): f64 lanes over the inner z loop, same operations in the same order, no FMA (`-C target-feature` must not enable fused contraction; Rust never contracts on its own) | ~10 % of gen | Bit-identical only if every lane does exactly the scalar IEEE ops (`floor` as `Self::floor`, the `& 0xFF` permutation gathers, `lerp`/`fade`/`grad` in the same order, the `values[idx] +=` accumulation order per octave). | exhaustive differential unit test vs. the scalar path (random coordinates, all octaves) plus the generation goldens | core-candidate (pure math), or layer |
| 8 | **Async region IO** (write-behind of the in-memory region files; read-ahead for chunks the player is about to need): the tick thread hands over finished NBT bytes and never waits for disk | `flush` writes whole region files (a MemFile clone) on the tick thread at every autosave. Not measured separately: the probe's region writes were 4-11 % of a phase, mostly zlib. | The file contents are unchanged. Reads must see writes still queued (a read-your-writes map, as vanilla's `ChunkIo.queuedChunks` does). The port does not model the File IO thread's identity-hash effect (D161: a harness artefact, gated in the oracle), so async IO must not feed anything into `IdentityHashes`. | `check_world_export.py`; region byte compare across runs (`regcmp`); kill-mid-save test | layer |
| 9 | Pending-tick spatial index maintained incrementally (per-chunk `BTreeSet<OrderedTick>` next to `ticks`) | the remaining O(ticks) pass per unload tick of #1 | Must mirror every insert/remove of `ticks` (`schedule_tick`, `restore_scheduled_tick`, `do_scheduled_ticks`, chunk load). Merging 4 neighbour sets in `OrderedTick` order gives the global order. | the #1 unit test plus oracle_ticks / long suites | core-candidate (after #1 shows the residual matters) |
| 10 | `do_scheduled_ticks` with `pop_first`, and a `VecDeque` (or an index) for `ticks_this_tick` (`willTickThisTick` still sees the rest, in order) | 1-3 % of busy / fly | None (same order). | oracle_ticks, redstone suites | core |
| 11 | Region load without the `Level` clone (`chunk_from_storage` takes the compound by value), NBT read with fewer `JString` copies | ~5 % of back | None (same values). The NBT write order stays the `JavaHashMap` order, which the saved bytes depend on. | testpar (entity/chunk NBT goldens), `check_world_export.py` | core |
| 12 | Packet encoding and CFB8 off-thread (per connection) | <1 % today; grows with players | Bytes per connection are the same; the order per connection is kept by a per-connection queue. | `check_multiplayer.py`, join tests | layer |
| 13 | Avoid the entity clone per tick (copy-on-write fields, or an "old state" snapshot only of the fields other entities read) | 5-10 % of entity-heavy ticks | High: the old-copy semantics are relied on by collisions, AI targeting and the tracker during the tick. | full suite + mob suites | layer (research) |
| 14 | Multithreaded tick phases (entities / random ticks in parallel, deterministic merge) | potentially large | Very high: one shared `World.random`, `Math.random`, entity ids, scheduled-tick ids and block updates in strict order. It only works for read-only phases (building chunk packets per player, tracker packet *encoding*), or with speculation and rollback. | determinism stress plus all goldens | layer (only read-only phases) |

## 4. What constrains reordering: the vanilla dependencies

- **Population order**: `load_chunk` -> `populate_neighbors` (the four conditional `populate_chunk_at`) is recursive.
  Population sets blocks in up to 4 chunks, generates missing ones (the cascades), schedules ticks (their ids order
  equal-time ticks), runs liquid ticks at once (`place_and_tick_liquid`), adds animals (entity ids), and keeps
  state across chunks (`big_oaks`, D31). It must stay serial and in vanilla order. Only raw terrain is per-chunk pure.
- **`World.random`**: weather, spawning, random ticks (`next_int_bounded` per ticking chunk), the light check per
  tick, item drops, liquid behaviour. It is also *reseeded* by structure scans during chunk generation. One draw more
  or less shifts everything after it.
- **Ticking-chunk order**: a `JavaHashMap` of `ChunkPos` with emulated identity hashes (`IdentityHashes`, D161),
  rebuilt every tick. Iterating it in another order changes the random-tick sequence.
- **Pending ticks**: `BTreeSet<OrderedTick>` (time, priority, insertion id), at most 1000 a tick, plus the list of
  this tick's ticks that repeaters inspect. The insertion id makes equal ticks order by scheduling order.
- **Entity update order**: `entity_order` (insertion order); entities tick as clones; removals are deferred.
- **Light update queue order**: the exact queue (32768 entries, packed relative coordinates, capacity checks)
  determines which cells are relit when the queue fills, so a different queue changes the light values.
- **`HashSet<ChunkPos>` tie-breaks (D161)**: in the original, the identity hashes come from the thread's xorshift.
  The port keeps one stream per world. Anything new that "draws" from it (or is ordered by it) changes the goldens.
- **Packets**: per connection in order. Chunk data is compressed by Java's zlib at level 6, byte-compared in the tests.
- **NBT**: compounds in `JavaHashMap<JString>` order, so saved bytes depend on insertion history.

## 5. Safe wins in the core (this branch)

### 5.1 The tick index for saves (`crates/mc-core/src/world/storage.rs`, `chunk_cache.rs`)

Before: `chunk_root` collected **all** pending ticks into a `Vec` for every chunk it saved (save-all, every unload,
the in-memory unload). Then `Chunk::write_nbt` kept those with x in `[cx*16-2, cx*16+16)` and the same for z.

After:
- `World::chunk_ticks(cx, cz, index)` returns the same subsequence: from the index bucket, or by filtering the ordered
  set directly with `write_nbt`'s wrapping arithmetic (no copy of the whole set).
- `World::tick_index()` makes the buckets in one pass. A tick at x belongs to the chunks `x >> 4 ..= (x + 2) >> 4`
  (and the same for z), proven equal to the predicate when nothing wraps. With |x| or |z| >= 2^30 there is no index;
  chunks with |cx| or |cz| >= 2^26 filter.
- `save_all_chunks` builds one index. `chunk_cache_tick` builds one per tick when at least 4 chunks are queued.
  Neither changes the tick set while the index is in use (`debug_assert` on its size and id counter, active in
  `checked`).
- `chunk_cache_tick` returns at once on an empty queue (the loop's `else { continue }` did nothing).

`write_nbt` still filters, so the result is the same even if a bucket had too much. Proof:
- unit test `the_tick_index_picks_what_write_nbt_picks` (3100 ticks, border and wrap cases, byte-compared NBT);
- the region files of a full probe run (gen, fly, back, save, busy, savebusy: 2158 chunks incl. their `TileTicks` and
  entities) are byte-identical between the baseline and the patched binary (decompressed chunk NBT; `crates/mc-server/examples/perf_probe/regcmp.py`);
- testpar release and checked (section 5.4).

### 5.2 `JavaHashMap::iter` without allocation (`crates/mc-jvm/src/hash_map.rs`)

`iter()` returned a `Box<dyn Iterator>` whose `flat_map` boxed one more iterator per bucket, empty ones included.
`Iter` now walks the buckets, a list bucket's slice, then a tree bucket's `next` chain from `first`. That is the same
order as the old `flat_map`, and the Java-order oracle tests (`oracle_hash_map`: order, tree bins, fuzz) pass.

### 5.3 Before / after (A = main 0c47316 + probe, B = this branch; interleaved; CPU seconds, median [min-max])

Three runs per side, interleaved A1 B1 A2 B2 A3 B3. The machine load was 19-100 % (other agents), so trust the
ratios, not the absolute seconds.

| phase | A (baseline) | B (this branch) | ratio of medians |
|---|---|---|---|
| gen (625 chunks) | 5.76 [5.46-7.37] | 5.16 [4.90-10.08] | 1.1x (noise: gen does not save) |
| fly (400 ticks, new terrain) | 39.7 [31.3-60.4] | 27.7 [23.4-37.2] | **1.4x** |
| back (401 ticks, saved terrain) | 29.5 [26.1-42.7] | 10.1 [9.4-11.5] | **2.9x** |
| save (866 chunks, 612 k pending ticks) | 16.2 [14.7-19.5] | 0.87 [0.86-0.92] | **18.6x** |
| busy (1200 ticks) | 24.0 [23.4-37.6] | 9.10 [8.8-15.2] | **2.6x** |
| savebusy (624 chunks, 52 ticks) | 0.67 [0.47-0.71] | 0.45 [0.41-0.57] | 1.5x |

All six runs wrote byte-identical region files: 2158 chunks, decompressed chunk NBT, A1 compared with A2, A3, B1, B2
and B3.

After the fix (profile of B, load 23-100 %), the remaining costs are:
- fly: chunk loading 49 % (population 37 %, terrain 10 %), lighting 21 %, zlib 16 % (chunk packets 11 %), the
  per-tick tick index 7 %;
- back: region read and NBT 20 %, zlib 18 %, the tick index 18 % (one pass over about 590 k ticks per unloading
  tick: candidate #9), entity ticks 13 %;
- busy: scheduled ticks 49 % (the repeater clocks 43 %, mostly their light updates), lighting 43 %, entity ticks 18 %.

The worst ticks are still generation spikes. fly p90 304 ms and max 1.4 s: vanilla generates the 21 chunks that come
into view synchronously, inside the movement packet's handling. Only the performance layer can change that (prefetch,
#6).

**Experiment for #3 (not committed): a fast chunk hasher.** `World.chunks` and `assumed_loaded` used a
`BuildHasherDefault<ChunkPosHasher>`: `write_i32` packs the two coordinates into a u64 and `finish` applies the
fmix64 finaliser. Only the probe was built; the client was not adapted.
gen only, five interleaved pairs, load 79-100 %:
- B (branch) 10.58 [5.87-10.80] s against hasher 4.41 [3.36-4.55] s, a pairwise 1.75-2.97x, median **2.3x**.
- Full runs (3 pairs): fly 26.8 -> 18.2 s, busy 11.2 -> 5.6 s, back unchanged within noise.
- Region files byte-identical (2158 chunks).
This is the next core change to make (it needs the client's `HashMap<(i32, i32), Chunk>` signatures moved to a
`ChunkMap` alias and a screens run).

### 5.4 Test proof

- `python -I tools/scripts/testpar.py --profile release --profile checked`: **906 passed, 0 failed** (build 380 s,
  tests 387 s wall). This includes `oracle_long` (autosaves at 900 / 1800), `oracle_hash_map` (Java order, tree bins,
  fuzz), the chunk / entity NBT goldens and the new unit test. The `debug_assert`s on the tick set are active in
  `checked`.
- `cargo clippy --release -p mc-jvm -p mc-core -p mc-server --all-targets --features mc-server/perf-probe`: clean.
- The client is not touched (no screens run needed).

## 6. Architecture sketch for the performance layer

Principle: **compute anything pure anywhere, commit everything observable on the tick thread in vanilla order.** The
faithful core stays the single source of truth. The layer adds work that runs ahead and is consumed at the exact
point vanilla would have computed it. Each piece sits behind a cargo feature (`perf-layer`) plus a runtime switch, so
the oracle suites can run with it on and off and compare.

| component | where it is bit-identical, and why | seam in the current code |
|---|---|---|
| **Deterministic parallel terrain** | `OverworldGenerator::generate(cx, cz)` (and the Nether / End generators) is a pure function of the seed and the position. A worker pool computes `RawChunk`s for predicted chunks (the view square in the movement direction, the spawn square at start). `load_chunk` takes a ready result, or computes it inline. Either way the bytes are the same. Structure scans (World.random reseeds), `load_order`, height map, population stay inline. | `World::load_chunk` -> `source.generator.generate(cx, cz)`: a `TerrainSource` trait (`fn raw(&mut self, cx, cz) -> RawChunk`) with the inline generator as the default and a prefetching pool as the layer. The generators need `Send` clones (they own their noise state). |
| **Off-thread compression** | zlib output depends only on the input bytes and the level. Snapshot the chunk data where vanilla builds the packet (`write_chunk_data`), compress in the pool, and join before the packet bytes are written to the outbox. The order per connection stays the order of `send`. | `mc_server::data::chunk_packet` / `chunks_packet` / `deflate_into_input_sized`; `RegionStorage::write` (`write_ref` + region compression). A `Compressor` handle with `compress_now` (default) and `submit`/`join` (layer). |
| **Async region IO** | File contents are unchanged. A read-your-writes map serves chunks queued but not yet written. The tick thread never waits for the disk (except on `stop`). | `RegionStorage` (`read`, `write`, `flush`): a `ChunkStore` trait; the layer runs a writer thread and read-ahead. |
| **Lighting** | It cannot be deferred: game logic reads light in the same tick (spawning, crops, `find_light`), and chunk packets carry it. What the layer can do is make it cheaper: the chunk-window accessor (#4), and a precomputed sky-light pass for freshly generated chunks off-thread. `generate_sky_light` is per chunk; the border checks (`check_border_light`, `next_border_light_check`) stay inline. A real off-thread light engine with a deterministic commit would need the commit to happen before every read, so it amounts to running inline. Not recommended. | `World::update_light` / `check_light` (core #4); `Chunk::from_blocks` + `populate_height_map` (per-chunk sky light: layer) |
| **SIMD noise** | Lane-wise IEEE ops in scalar order (no FMA, no reassociation). Differential-tested against the scalar path. | `crate::noise::ImprovedNoise::add`, `PerlinNoise::get_region`: a `cfg(feature = "simd-noise")` body |
| **Packet encoding / encryption** | Per connection: the same bytes in the same order. | `Net::send` (`net_mode` outbox) and `netio::Listener::poll`: a writer thread per connection |
| **Multithreaded tick phases** | Only read-only phases: building chunk packets for many players, tracker packet encoding, saving NBT of chunks already decided. Everything that draws a `Random`, assigns an id, or sets a block stays serial. | `Net::entity_map_tick` (encoding), `chunk_map_tick_impl` (packet build), `save_all_chunks` (NBT per chunk in parallel, written in sorted order) |

A **determinism-stress test** is needed for every layer component. Run the same scenario (fly + back + busy +
save) with the layer off, on with 1 worker, and on with N workers under artificial jitter (random sleeps in the
workers). Compare tick by tick: packet streams (hash per tick per connection), `World.random` seed, entity states
(`estate`), the pending-tick set, and the region files at the end. Any difference fails. The probe here is the
starting point: it already writes the region files that `regcmp.py` compares. The oracle suites then run with the
layer on (`--features perf-layer`) as a second testpar pass.

## 7. Prior art (read-only; ideas, not code)

| project | licence | target | what is reusable as an idea |
|---|---|---|---|
| [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) | **GPL-3.0** (server); plugin API crates MIT / Apache-2.0 | latest Java (and Bedrock WIP) | **Chunk system** (`pumpkin-world/src/chunk_system`): a dedicated "Schedule" thread owns a dependency DAG of (chunk, stage) nodes. Stages declare read / write radii; tasks run when their in-degree is 0 and their read area is present; a rayon pool (`cpus/2`, clamped 2..16) generates; chunks are *moved* out of their holders into the task (no locks) and sent back over a channel; IO runs as tokio tasks. Scheduling order is explicitly non-deterministic (heap ties, rayon completion order). That is fine for modern worldgen, whose stages are designed to be order-independent, and impossible for 1.6.4 population, which is order-dependent. The *stage + radius + move-out* model fits our terrain-only prefetch. **Palette** (`chunk/palette.rs`): `Homogeneous(v)` / `Heterogeneous` with counts, indexed `u8` storage up to 256 entries, collapse back to homogeneous; good for memory, but 1.6.4 sections are fixed `byte[4096]` + nibbles, and those flat arrays are faster for us. tokio + rayon split; DashMap chunk cache. |
| [FerrumC](https://github.com/ferrumc-rs/ferrumc) | **MIT** (README) | 1.21.8 | Says outright that it "is not intended to be a perfect match for the vanilla server". bevy_ecs for lock-free parallel systems, tokio networking, heed (LMDB) as the chunk store instead of region files (with Anvil import), custom NBT / Anvil codecs with SIMD, yazi compression, a stress-test bot (`tools/stress-bot`). Reusable ideas: a stress bot driving many connections (our probe drives one player in-process); a K/V chunk cache layer in front of region files for the layer's async IO. ECS parallelism does not transfer to a bug-for-bug 1.6.4 tick. |
| [Valence](https://github.com/valence-rs/valence) | **MIT** | latest stable at the time (1.20.x) | A framework on bevy_ecs; vanilla mechanics are left to plugins; read-only Anvil. Useful as a reference for an ECS-shaped protocol layer, not for parity. |

Licence note: Pumpkin is GPL-3.0, so copying its code would put this repository under the GPL. Use only ideas
from it. FerrumC and Valence are MIT: small pieces could be reused with the copyright notice, but neither has 1.6.4
formats (anvil 1.6.4 sections, pre-flattening ids, the 1.6.4 protocol), so in practice only the ideas transfer.

How much they give up: all three accept non-vanilla scheduling (parallel worldgen in completion order, ECS system
order, approximated mechanics). None of them reproduces a vanilla `Random` stream across ticks, which is the property
that rules out most "parallelise the tick" ideas for us. What does transfer: moving chunks between threads instead of
locking them, stage/radius dependency graphs for the pure part of generation, async IO with a write-behind cache,
compression off the main thread, and a stress client.
