# PERF.md - where the port spends its time, and how it could run much faster without changing what it does

Status: round 1 study 2026-10-13; round 2 (core changes, the performance layer, the client) 2026-10-14, section 8;
round 3, section 9; round 4 (what Lithium, C2ME, FerriteCore, ImmediatelyFast, Krypton, Dynamic FPS and Better Block
Entities do, the parity-safe adoptions, the background frame cap) 2026-10-14, section 10; round 5 (frame pacing), section 11;
round 6 (chunk-load storms, several exploring players: meshes made ahead, packet 51 off the tick thread) 2026-10-15, section 12;
round 7 (pending ticks in time buckets, the client's far pick from columns, ore veins) 2026-10-15, section 13. Round 8 (occlusion culling that changes no pixel, client) 2026-10-17, section 14. Parity is the first rule (CLAUDE.md). Each optimisation below is judged by one question:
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

## 8. Round 2 (2026-10-14): a faster core, the performance layer, the client

Round 2 put candidates #1 to #11 of section 3 into practice. The mechanical, order-preserving ones went into the core.
The work-anywhere ones went into the performance layer, behind the cargo feature `perf-layer`, which is off by
default.

### 8.1 Method additions

- **Probe digest.** `perf_probe --digest` writes `digest.txt`, one line per tick. Each line has the hash of every
  byte sent to the client that tick, `World.random`'s seed, the entity count, the pending-tick count and the
  loaded-chunk count. Two runs are identical only when their digests are identical and their region files are
  identical.
- **Region and digest comparison.** `crates/mc-server/examples/perf_probe/stress.py EXE OUT REF CONFIG...` runs the
  probe once per layer configuration (`off`, `w<N>`, `w<N>j<SEED>`) and compares each run with a reference run. It
  compares the decompressed chunk NBT, as `regcmp.py` does. It also compares the **raw stored sectors**: the location
  table and the compressed bytes. So the bytes zlib produced and the sector allocation are covered too. Only the
  timestamp table is ignored, because it holds wall-clock times. Last, it compares the per-tick digest. The runs in
  this section used the same check through a scratchpad script (`cmpruns.py`).
- **Client.** `MC_FRAME_LOG=<file>` gives the main thread's CPU time per frame, split by span. The spans are ticks,
  simulate, remesh, world, cull, terrain, entities, particles, gui and swap. The log also counts the sections meshed
  and reports the CPU and wall time of `compile_all` at load. `MC_PROFILE=<dir>` (client feature `perf-probe`, off by
  default) runs the probe's sampler on the main thread. `MC_SANDBOX_PLAY=fly[:speed]` makes the creative body fly
  east through new terrain from tick 20.
- **Load.** Other agents kept the 32-core machine at 60-100 % load for most of the session. Every A/B below is
  interleaved, with three runs per variant. Each cell gives the median and the [min-max] of the CPU seconds. Where
  the load varied, the round with the lowest load is quoted separately. **A difference under ~30 % is not
  significant here.**

### 8.2 Core changes (all in the faithful core, no feature)

| commit | change | why it is the same |
|---|---|---|
| 630aadc | `mc_core::pos_hash`: a fmix64 hasher for `World.chunks`, `assumed_loaded`, `entity_sections`, `saved_chunks` / `saved_entities` / `foreign_entities`, `ticks_at`, the tick index, the region cache, the server's chunk holders. The client names the map as `ChunkMap`. `chunk_at` / `loaded_mut` drop one lookup. | These maps used `RandomState`, so their iteration order was already random per run, and no golden could depend on it. Their iteration sites are order-independent or sorted. |
| 23a5b93 | `do_scheduled_ticks`: `first()` + `pop_first()` replace `iter().next()` + `remove`. The list of this tick's ticks is a `VecDeque` popped from the front, where it was a `Vec` with `remove(0)`. A chunk read from a region moves `Level` out instead of cloning it. | The same elements are taken in the same order. `willTickThisTick` sees the same rest. The `Entities` key is replaced in place, so the compound's order is unchanged. |
| 85bcc9d | `get_block`, `get_block_metadata`, `has_sky_access`, `get_light`, `get_height` and `set_light` look the chunk up once. | A missing chunk still loads or generates (`getChunkAt`). A chunk that is only assumed loaded still panics. |
| dd1e3e6 | `Chunk::load_level` takes `Level` by value. `createChunkFromNbt` moves the arrays into the chunk (height map, sections, the section arrays, biomes, tile entities). | It reads the same values, and its checks and errors come in the same order. The relocated-chunk path hands its ticks over twice, as before. |
| cc8e96c | `ticks_by_chunk`: the pending ticks are also kept in buckets by (x >> 4, z >> 4). A chunk save merges 4 buckets instead of filtering the whole set. This replaces the index pass that `chunk_cache_tick` made on every tick (round-1 candidate #9). | The set changes at exactly two places, and both update the buckets. The result is sorted back into the set's order. `checked` builds assert that it equals the full filter. A tick with \|priority\| >= 2^30 turns the buckets off: `priority - other.priority` could wrap there, so the order might not be total. The world then falls back to the old paths. |

**Proof.**
- Full `testpar` (release + checked) passed on every core commit, each time on a snapshot worktree: 924 passed,
  0 failed (23a5b93, 85bcc9d, 4c402ab, ac14000).
- Screens: 85 / 85 scenes at 0.000 % after the hasher (the client type change) and again after the client changes
  of 8.4.
- Regions: the probe's six phases write 2158 chunks. Their region files (NBT and raw sectors) and their per-tick
  digests are identical in 18 runs across 6 binaries: A ×6, B1 ×3, C ×3, F ×3, D2 and E (`ab-r1`, `ab-m1`, `f1`).

**Gains** (A = main before round 2, F = all core changes; interleaved; CPU s, median [min-max]):

| phase | A | F | ratio | quiet round (load 1-3 %): A3 -> F3 |
|---|---|---|---|---|
| gen (625 chunks) | 5.24 [4.74-9.80] | 2.00 [1.75-2.12] | **2.6x** | 4.74 -> 1.75 (2.7x) |
| fly (400 ticks) | 38.5 [33.8-44.2] | 15.2 [11.9-22.1] | **2.5x** | 38.5 -> 11.9 (3.2x) |
| back (401 ticks) | 15.9 [13.4-23.7] | 11.4 [7.9-24.5] | 1.4x | 15.9 -> 7.9 (2.0x) |
| save (866 chunks) | 1.22 [0.86-1.68] | 0.78 [0.78-1.36] | 1.6x | 1.22 -> 0.78 |
| busy (1200 ticks) | 11.2 [10.7-21.0] | 10.8 [5.8-16.1] | (noise) | 10.7 -> 5.8 (1.8x) |

The hasher alone, measured in this session (`ab-r1`, A against B1): gen 8.05 -> 3.03 s, fly 41.7 -> 21.1 s.

After the core changes, the fly profile (C) is: chunk loading 37 %, **zlib 27 %** (region writes and chunk
packets), population 18 % and lighting. In gen, raw terrain is 38 %: `ImprovedNoise::add` alone is 25 % self time,
population 53 %, and chunk lookups (`chunk_at` + `is_chunk_loaded_at`) 23 % self time. That 23 % is now cache
misses, not hashing. These shares are what the layer takes off the tick thread.

### 8.3 The performance layer (`--features perf-layer`, mc-core / mc-server / client)

**Principle** (D190): pure work runs anywhere. What the game observes is committed on the tick thread, at the
vanilla moment, in vanilla order. Each result is used only where it equals what the core would have computed
inline.

**Runtime switches.**
- `MC_PERF_LAYER=0`: off (the layer is on when the feature is built in).
- `MC_PERF_WORKERS=N`: workers per pool (default: half the logical CPUs, 1-8).
- `MC_PERF_JITTER=SEED`: every worker sleeps a random 0-2 ms before and after each job. On Windows a sleep lasts at
  least one 15.6 ms timer tick, so the jitter is coarse.

**The pool** (`mc_core::perf::pool`). Workers own their state and are keyed by job.
- `take(k)` hands over a finished result or waits for a running job.
- A job that is still queued is withdrawn, and the caller computes inline.
- A job that panics gives no result, so the tick thread computes it and panics at the vanilla moment.
- Nothing in the pool draws a game `Random`, assigns an id or touches the identity hashes.

**The seams**:

| component | seam (file) | what moves off the tick thread | what stays, and why it is the same |
|---|---|---|---|
| Terrain | `World::load_chunk` -> `ChunkSource.terrain` (`perf/terrain.rs`) | `OverworldGenerator::generate` and `World::chunk_from_raw` (`from_blocks`, biomes, `populateHeightMap`: height map and sky light). Each worker has its own `OverworldGenerator::new(seed, type)`. | `generate` is a function of (seed, type, cx, cz). It reseeds the generator `Random` first. The worker returns that Random's state after `generate`, and the tick thread copies it into the world's generator, because population shares it (a cascade reseeds it mid-population). Structure scans (`World.random` reseeds), `load_order` / `cascades`, the insert and population stay inline. Overworld only. |
| Predictions | `World::prefetch_around` / `prefetch_chunks` (`world/prefetch.rs`); called by `prepare_spawn_area` (the area and its ring), `chunk_map_add_player` / `chunk_map_move_player` (the view square + 2) and the client's `simulate` | read-only filters: not loaded, not saved, not in the region header | A wrong prediction wastes a worker's time and changes nothing else. Unused results are evicted (cap 1024). |
| Region read-ahead | `RegionStorage::read` / `read_ahead` (`perf/region_io.rs`) | `ChunkStream::read_nbt` (inflate + NBT parse) of a snapshot of the stored bytes | The snapshot records its sector range. A write to that region drops every read-ahead whose sectors it overwrites (the old range and the new range) and the written chunk's own. The rest of a region file is never touched by a write, so the parse equals an inline read. |
| Write-behind zlib | `RegionStorage::write` / `apply_pending` / `flush` | `zlib_compress` of the chunk NBT (the same zlib at level 6, so the same bytes) | Writes are applied to the region file **in their order**, because sector allocation depends on it. They are applied as soon as they are ready, and at the latest before the region is read, read ahead or flushed (read-your-writes, like vanilla's `ChunkIo.queuedChunks`). |
| Chunk-batch packets | `server_player_tick` -> `Net::send_chunks_deferred` / `resolve_deferred` (`mc-server/src/deferred.rs`) | `deflate_into_input_sized` of the 5-chunk batch | The chunk bytes are taken at the vanilla moment. The packet's place in the stream is reserved: an outbox offset, or a `sent` placeholder. It is encoded into that place at the end of `Server::tick`, and whenever `Server::net()` is read. Between ticks (log tick pinned) the packet is sent inline. |
| Client meshing | `render_world::compile_chunks` (scoped threads), `Game::compile_dirty` (groups of `take_next` calls) | `compile_chunk` per section; `compile_all` at load | Each mesh is a function of the chunk data. Results are uploaded in the calls' order. The chunk map is shared read-only while the main thread waits inside the scope; the `unsafe impl Sync` covers the `Cell`s it never changes. **Behind the flag on purpose:** grouping checks the 12 ms budget after W calls instead of after each, so a frame can get more sections ready than inline (D181's order of *which* sections mesh first is kept). |

**Proof.**
- Whole suite with the layer on (`testpar --features mc-server/perf-layer`, snapshot 9cfd851):
  - release + checked, default workers (8): **930 passed, 0 failed**. The first try at 4c402ab had one failure, the
    layer's own unit test: it took jobs that were still queued and found no result. Fixed: it now waits for the
    workers.
  - release, `MC_PERF_WORKERS=1 MC_PERF_JITTER=99`: **465 passed, 0 failed**.
  - release, `MC_PERF_WORKERS=3 MC_PERF_JITTER=7`: **465 passed, 0 failed**.
- Unit tests: `perf::pool` (take, wait, withdraw, discard, evict, jitter). `perf::terrain`: worker chunks are equal
  to inline chunks (NBT plus the fields NBT does not keep) for two seeds, generator types Default and LargeBiomes,
  and the generator `Random` state matches.
- Determinism stress on the probe (fly + back + save + busy + savebusy). Every run below had identical region files
  (NBT and raw sectors) and an identical per-tick digest, all equal to main's (`sha 57303daec89d`):
  - terrain only (L2): off, w1, w2, w8, w16, w1+jitter, w2+jitter, w8+jitter, w16+jitter (9 runs);
  - + region IO (L3): w8;
  - + deferred packets (L4): w8, w2+jitter;
  - all of it (L5): three default runs (`ab-m1`) and the final set off, w1, w2, w16, w1+jitter, w4+jitter,
    w16+jitter (`stress-final`).
- Screens with the client layer (`MCR_CLIENT_FEATURES=perf-layer screens.py all`): see 8.4.

**Gains** (F = core, L5 = core + layer with 8 workers; interleaved, `ab-m1`; CPU s of the tick thread, wall in brackets):

| phase | F | L5 | quiet round: F3 -> L53 (CPU / wall) |
|---|---|---|---|
| gen | 2.00 [1.75-2.12] | 1.99 [1.05-2.07] | 1.75 / 1.76 -> **1.05 / 1.06** (1.7x) |
| fly | 15.2 [11.9-22.1] | 16.5 [8.1-16.9] | 11.9 / 11.9 -> **8.1 / 8.7** (1.5x CPU, 1.4x wall) |
| back | 11.4 [7.9-24.5] | 10.1 [6.7-16.0] | 7.9 / 7.9 -> 6.7 / 7.2 (1.2x) |
| save | 0.78 [0.78-1.36] | 0.34 [0.24-0.47] | 0.78 -> **0.24** (3.3x) |
| busy | 10.8 [5.8-16.1] | 5.5 [4.8-11.5] | 5.8 -> 4.8 |
| savebusy | 0.57 [0.40-0.75] | 0.07 [0.07-0.09] | 0.40 -> 0.07 (6x) |

**How reliable these are.** The CPU column is the tick thread's cycles. It excludes the workers, which are the
point of the layer. On a quiet machine the wall time follows the CPU time (L53: fly 8.7 s wall). On a saturated
machine the workers do not get cores. The tick thread then waits for them, and the wall time can be **worse than
inline**: L51 had fly 16.9 s CPU against 21.9 s wall, and L52 had gen 3.76 s wall against 2.0 s CPU. So the layer
pays off when there are free cores, as on a player's machine. On our shared test machine it does not. The default
build therefore keeps it off. Each gain above comes from one quiet round and three noisy ones, so treat it as an
indication. Its direction is consistent with the profile shares (zlib 27 % of fly; terrain 38 % of gen).

### 8.4 Client

**Where a flying frame goes** (`MC_PROFILE`, sandbox `fly:1`, 400 ticks, before round 2's client changes; inclusive
shares of the main thread):

| share | what |
|---|---|
| 30 % | meshing (`compile_dirty` -> `compile_chunk`; AO tesselation, then `ChunkMapView` lookups) |
| 19 % | entities (`render_entities`; held / extruded items go through a thread-local tesselator per vertex) |
| 17 % | terrain lists (`render_pass`: a SipHash lookup per window slot per pass, about 10 k per frame) |
| 14 % | the sandbox world's generation and tick (`simulate`) |
| 5 % | culling |
| 12-18 % | SipHash on (i32, i32, i32) section keys, spread over the rows above |

**Changes.**
- **ac14000 (default build):**
  - The position hasher for `MeshQueue`'s dirty set and states, `WorldRenderer.sections` and the torch check's
    hashes. These are only looked up; the order lives in the dirty list and the sorted slots.
  - `ChunkMapView::around`: the 3 x 3 chunk window of a section is looked up once per compile.
  - `Tesselator::end` keeps its vertex allocation.
  - `draw_extruded` borrows the shared tesselator once per item, not once per vertex.
  - Every GL call and every vertex is the same, in the same order.
- **Client layer:** parallel `compile_chunks` / `compile_all`, and grouped `take_next` calls (8.3).

**Proof.** `screens.py all`: **85 / 85 at 0.000 %** after the default changes (twice: c1, then c2 with the
tesselator changes). The explore scene, rendered 9 times (3 rounds of b1, c4, c5), produced **byte-identical
screenshots**. b1 is the base, c4 the round-2 default build, c5 the client layer. The client-layer screens run is in
8.6.

**Gains.**

| measurement | before (b1) | default (c4) | layer (c5 / c6) |
|---|---|---|---|
| `compile_all`, explore scene (CPU ms, 3 rounds) | 3492 [3250-7118] | 2934 [2858-2942] (1.19x) | wall **393-419 ms** on a quiet machine (7.5x against c4); 2184 at 100 % load |
| fly: main-thread ms per section meshed | 1.79 [1.36-2.36] | 1.94 [0.92-2.70] | c6 **0.49 [0.46-0.71]** |
| fly: sections meshed in the 400 ticks | 2930 [2488-3910] | 2937 [2187-5502] | c6 **6234 [4426-6626]** |

The fly runs were all at 94-100 % load, so the per-frame numbers (median world render 3-8 ms) are noise. The
default changes show only in the deterministic measurement: `compile_all` 1.19x. With grouped meshing the client
meshed 2.1x more sections at half the main-thread cost per section. Its frame count was lower, though (fps) on the
saturated machine, because the meshing threads competed with the main thread. That is one more reason it stays
behind the flag.

### 8.5 Rejected or left out, and why

- **Speculative chunk-packet compression in the core** (compressing the next tick's batch ahead and checking its
  bytes at send time). The deferred encoding does the same work without guessing, so speculation was dropped.
- **Deferring the encoding without the layer.** The default path still encodes at once, so the tests' packet logs
  see exactly the old timing.
- **An `update_light` chunk window.** The single-lookup reads took most of the gain. A window over `&mut Chunk`
  needs `get_disjoint_mut` of 16 keys per call, which costs more than it saves on the common short calls. It is left
  for a later round (see 8.7).
- **`glIsEnabled(GL_CULL_FACE)` in `render_entities`.** It is 5 % of the client profile, but it is a driver sync
  point. Replacing it with tracked state would need a proof of the GL state at that point on every path. It is not
  done.
- **zlib-ng / libdeflate.** Their output bytes differ, as in round 1.
- **Parallel tick phases.** As in round 1, no vanilla `Random` stream would survive them.

### 8.6 Final runs of this round

- Determinism stress on the complete layer (L5: off, w1, w2, w16, w1+jitter, w4+jitter, w16+jitter): all 7 runs had
  identical region files (NBT and raw sectors) and identical per-tick digests (`sha 57303daec89d`, the same as main's).
  The w2 run had the machine to itself (load 3 %): gen **0.98 s CPU / 1.00 s wall** and fly **10.2 / 11.0 s**, against
  F3's 1.75 / 11.9. With jitter the wall times grow (gen 7-15 s), because Windows sleeps last at least one 15.6 ms
  timer tick. The CPU times and the output do not change.
- Screens with the client layer (`MCR_CLIENT_FEATURES=perf-layer screens.py all`: parallel `compile_all` and grouped
  meshing): **85 / 85 at 0.000 %**.
- testpar at 46d4214, release + checked: **924 passed, 0 failed**. With `--features mc-server/perf-layer
  --features client/perf-layer`, release: **465 passed, 0 failed**.
- Clippy: clean on the workspace with `--all-targets`, both with the default features and with
  `mc-server/perf-probe,mc-server/perf-layer,client/perf-layer,client/perf-probe`.

### 8.7 What is left, ranked

1. **The client meshing scheduler.** Group by measured wall time instead of a fixed W, and on a persistent pool, so
   fps does not drop on a busy machine. Then try snapshot-based async meshing that uploads in order a frame later.
   That one changes which sections are ready in which frame, so it stays behind the flag.
2. **A chunk store with a last-chunk cache, or a slab plus an index, in the core.** `chunk_at` + `is_chunk_loaded_at`
   are still 23 % of gen's self time, now as cache misses.
3. **SIMD noise** (#7). `ImprovedNoise::add` is 25 % self time of the tick thread's gen without the layer, and it
   would also speed up the workers.
4. **Entity rendering in the client** (19 % of a flying frame): the model tesselation per frame, and the thread-local
   accesses in `tv` / `tvd`.
5. **Write-behind of region *files*.** `flush` still writes whole files on the tick thread at each autosave.
6. **Per-connection packet encoding and CFB8 on threads**, for many players (#12).
7. **Population** stays serial (53 % of gen). This is inherent (section 4).

## 9. Round 3 (2026-10-14): noise, a chunk-address cache, the client's model parts, a meshing scheduler

Order of work: the ranked list of 8.7. Method as in 8.1 (probe digest, `stress.py`, `MC_FRAME_LOG`, interleaved runs).
The machine had 60-100 % load from other agents during every measurement below; where a number is a minimum it is the
quietest of the interleaved runs.

### 9.1 Changes

| commit | change | why it is the same |
|---|---|---|
| c178bcc | **Branch-free Perlin gradients** (`noise.rs`). `grad2` / `grad3` selected their operands with hash-dependent `if` chains, which mispredicted about half the time. Now a 16-entry table gives the operand index and a sign-bit xor replaces `-u`. | Same operands, same operations, same order: `-u` is a sign-bit flip, also for zeros and NaN. `noise_tests.rs` keeps the old branchy code as the oracle: every hash against specials (signed zeros, inf, NaN, denormals), and `add` over 6000 random cases (seeds, positions, sizes, scales; the real 5x33x5 and 16x1x16 shapes) = more than 1 M samples, compared as bits. |
| 3beee9b | **`ChunkLookup`** (`world/chunk_lookup.rs`): `World.chunks` is wrapped; a 64-slot direct-mapped cache (cx&7, cz&7) holds the address of the chunk last seen in each slot. `get` / `contains_key` / `get_mut` check the slot first. `insert` / `remove` clear it. | Lookups only: the map, its insertion order and its removals are untouched, so no iteration order can change. A slot holds an address inside the map's table; a table moves its elements only on a structural change, and the only ones are `insert` / `remove`, which clear every slot. `chunk_map()` still returns the plain map. Debug builds (the `checked` profile) verify every hit against the map. A 200 k-operation random test compares it with a `HashMap`. `get_mut` reuses a slot only when its address came from `HashMap::get_mut` (a `writable` flag per slot), otherwise it looks up with `get_mut` and refills the slot, so no `&mut` is derived from a shared borrow (the coordinator's fix of the first version's `*const` -> `*mut` cast). |
| af75252 | **Client: no `glIsEnabled(CULL_FACE)` in `render_entities`.** It is a driver sync point (16 % of the samples of a flying frame sat in it). | Face culling is on there: `render_world` enables it, both cloud paths re-enable it, nothing between touches it. An always-on assert over `screens.py all` (85 scenes) and a sandbox fly run never fired; a debug assertion stays. |
| bed90ee | **Client: entity model parts as display lists** (`ModelPart.compile`). `Part::call_list` issued about 66 immediate-mode GL calls per box per frame. It now compiles the box into a list on first use (per scale) and calls it. | The list holds the same commands in the same order, so it draws, and leaves the current normal and texture coordinate, exactly as before. |
| 070cea2 | **Meshing scheduler (perf-layer only).** `compile_dirty` merged a fixed `workers` calls per parallel group. The group now follows the measured wall time per call (exponential average kept across frames) and is chosen to fit what is left of the 12 ms budget. `MC_MESH_SCHED=fixed` restores the old group. | The picks and their order come from `take_next` and do not depend on the group size. Behind the flag, as the grouping itself. |

### 9.2 Proof

- testpar at 070cea2: release **486 passed, 0 failed**; checked **486 passed, 0 failed**; release with
  `--features mc-server/perf-layer --features client/perf-layer` **489 passed, 0 failed** (3 more tests: the noise
  tests, the cache test... and the scheduler test, which only builds with the client feature).
- Probe: region files (NBT and raw sectors) and per-tick digests identical to main's in 9 runs: the faithful core
  twice, and the layer with off, w1, w2, w8, w16, w2j7, w4j9.
- Screens: **85 of 85 at 0.000 %** after the display lists (default build) and with `MCR_CLIENT_FEATURES=perf-layer`
  after the scheduler. The 122-entity benchmark scene is byte-identical before and after.

### 9.3 Gains (CPU s of the tick thread, A = main before round 3, F = round 3, interleaved, 4 rounds)

| phase | A | F | quietest run, A -> F |
|---|---|---|---|
| gen (625 chunks) | 3.63 [1.83-3.75] | 2.08 [1.17-2.58] | 1.83 -> 1.17 (**1.56x**) |
| fly | 19.78 [10.60-19.92] | 12.86 [8.49-16.75] | 10.60 -> 8.49 (1.25x) |
| back, busy, save | no difference beyond noise | | |

A 12-run gen-only series (load 8-20 %) gives the split: A 1.95 [1.81-3.33] -> noise only 1.41 [1.32-2.11] ->
noise + cache 1.18 [1.16-1.26] (**1.65x** altogether). The gen profile after the changes: `ImprovedNoise::add` fell
from 35 % to 13 % of self time (3x faster in the unit benchmark on the terrain call shape), and the chunk lookups
(`is_chunk_loaded_at`, hash probing) from about 20 % to about 8 %. Fly gains less because zlib is now 40 % of it
(`longest_match` 22 %, `deflate_slow` 13 %, mostly the per-byte `INSERT_STRING` in long matches).

Client: the entity cost in the 122-entity scene was 0.9 ms a frame on a quiet machine (the display-list change
removes ~66 calls per box; with the GPU shared by other agents the timer showed 4.9 -> 4.3 ms median, +-10 %, so this
is an indication, not a measurement). Removing `glIsEnabled` moved the driver wait to a later call (the world span as a
whole did not shrink on this machine); it is kept because the query was redundant and it lets the CPU run ahead.
Scheduler, fly under load (4 interleaved pairs, frames after the first 40): frames over 20 ms 218 [182-463] -> 172
[87-387], p99 frame 29.6 [26-152] -> 28.5 [22-41] ms, but sections meshed 13.0 k [7.2-14.0] -> 9.7 k [7.8-11.8]: it
keeps the budget and pays for it in throughput. Indicative only.

### 9.4 Not done, and why

- **SIMD noise.** After the branch-free gradients `add` is 13 % of gen and 5 % of fly. A lane-per-`iy` version needs
  gathers for the permutation table and a select for vanilla's "reuse the old corner values while `py` is unchanged"
  quirk (the reused values use the *old* `dy`); the gain left is about 3 % of fly. Not worth the risk. If it is ever
  done, the same bit-exact test (`noise_tests.rs`) applies.
- **zlib** (40 % of fly): a faster `longest_match` / `INSERT_STRING` with the same output means patching the vendored
  C of `libz-sys` (word-wise compare, bulk hash insertion for runs). Output-identical in principle, but it is a C
  change with a large blast radius for about 5-10 % of fly.
- **Entity rendering beyond the display lists.** The remaining cost is the vanilla call sequence (`Lighting`, matrices,
  the tesselator draws of items and shadows); `glGetFloatv` in the frustum (`cull`, 0.3-0.6 ms) is a sync point too,
  but replacing it needs the driver's exact matrices, and the cull flags decide the compile order (D181).
- **Tick buckets** (`ticks_by_chunk`) as hash maps by tick id: saves about half of `insert_tick` (2-3 % of gen).
- **NBT key allocation** (`JString::from`, `drop` of compounds: about 6 % of fly) and **a persistent meshing pool**.

## 10. Round 4 (2026-10-14): what the modern optimisation mods do, and what of it keeps parity

Round 4 studied seven mods that make modern Minecraft much faster while it still plays and looks vanilla, mapped
their techniques onto 1.6.4 and this port, adopted the ones that keep complete parity, and added a background frame
cap (Dynamic FPS) as an optional, non-vanilla convenience. Method as in 8.1 and 9 (probe digest, region compare,
`MC_FRAME_LOG`, interleaved A B A B runs, CPU time). Licences were checked on GitHub (repository licence field and
licence files) on 2026-10-14. No code was copied from any of them; where an idea was adopted, the code says so
(D191).

### 10.1 The mods

**Lithium** (CaffeineMC/lithium, **LGPL-3.0**). About 170 small, separately switchable patches ("mixins") of the
game's internals, on client and server.
- *How it argues parity.* The README promises no change to game mechanics or visuals. Each patch is a self-contained
  "patch set" that can be turned off on its own. Code that must mimic vanilla is marked `[VanillaCopy]`. Patches that
  do change something are quarantined: `mixin.minimal_nonvanilla.*` documents each deviation (spawning sums in another
  float order, chunk-ticket unload order, empty-space search within 1e-7), and some others carry a "Non-vanilla
  behavior" note (`world.explosions.block_raycast.skip_air`: blocks placed by the same explosion survive it;
  `ai.poi.fast_portals`: fewer chunks border-loaded for a tick). There is no differential test against vanilla in the
  repository: equivalence rests on code review, the per-patch switches and bug reports. This project's oracle is the
  stronger proof; Lithium's habit of naming every deviation is what transfers.
- *Techniques and how they map onto 1.6.4 and this port:*

| Lithium area | technique | here |
|---|---|---|
| `world.explosions.block_raycast` | an explosion ray reads each block once, not at every 0.3 step | **adopted** (10.3): exact, nothing changes the world during the rays |
| `world.explosions.block_raycast.skip_air` | skip air blocks in the affected set | rejected: Lithium itself documents the deviation |
| `world.explosions.entity_raycast` | fewer block reads in `getBlockDensity` | not done: `block_density` is a few % of an explosion; same idea as above, candidate |
| `world.inline_block_access`, `world.chunk_access`, `util.chunk_access` | fewer indirections per block / chunk access | done in rounds 2-3 (single lookups, `ChunkLookup`) |
| `entity.collisions.*`, `entity.fast_retrieval`, `chunk.entity_class_groups` | block collisions through direct section access; entity queries per section | the port already reads one section per block and queries entities per chunk section (`entities_in_box`); 3 % of a busy tick left |
| `collections.entity_ticking`, `collections.entity_by_type` | cheaper entity collections | **adopted** in spirit: `World.entity_map` with the fast deterministic hasher (10.3) |
| `world.tick_scheduler` | faster scheduled-tick collections | done in round 2 (`pop_first`, `VecDeque`, per-chunk buckets) |
| `world.chunk_ticking.random_block_ticking` | decide the random tick early, fast block search | 1.6.4 already skips sections without random-ticking blocks (`getNeedsRandomTick`); the LCG draws per section must stay |
| `world.block_entity_ticking.sleeping` (furnace, hopper, brewing stand, chest lid) | idle block entities stop ticking until woken | not done: a 1.6.4 chest counts `ticksSinceSync` every tick and a hopper its cooldown, so few ticks are true no-ops, and the Rust tick loop over them is cheap; it would need a proof per kind |
| `block.hopper` | inventory caches and change listeners | not applicable as such: the port's hoppers look up block entities only (no minecart inventories yet) |
| `ai.pathing` | a chunk cache for path finding | 1.6.4 already uses `ChunkCache`; the port's search map now uses the fast hasher (10.3) |
| `alloc.*` | fewer allocations (`BlockPos`, `Direction.values()`, NBT maps) | mostly Java-only (boxing, `enum.values()` copies, streams). The port's equivalent is the NBT lookup without a key allocation (10.3) |
| `alloc.nbt` | NBT compounds on a fastutil map | rejected: it changes the key order, and the saved bytes depend on the `JavaHashMap` order |
| `ai.poi`, `ai.sensor`, `ai.task`, `collections.brain`, `world.game_events`, `shapes.*`, `block.flatten_states`, `chunk.palette`, `world.combined_heightmap_update`, `math.sine_lut` | brains, POIs, vibrations, voxel shapes, block states, palettes, four height maps | do not exist in 1.6.4 (sine: the port uses the vanilla 65536-entry table, which is already exact) |

**C2ME** (RelativityMC/C2ME-fabric). Licence: **MIT** for everything except `c2me-opts-accel-opencl/`, which is
**All Rights Reserved** (`LICENSE.md`, `licenses/LICENSE-ARR.txt`; the GitHub licence field shows NOASSERTION because
of the mix). It runs chunk generation, loading and saving concurrently: a scheduler over generation stages (FlowSched),
its own chunk serializer and IO, threaded lighting, a biome cache, native / vectorised math, fewer allocations.
- *Determinism.* Its README notes that modern vanilla world generation is itself not deterministic across runs (same
  seed, different worlds in places), and it does not promise more than vanilla does. It has modules that fix
  vanilla's own threading bugs (`fixes-worldgen-threading-issues`, `fixes-chunkio-threading-issues`) and a checked
  thread-local world Random that reports misuse. It asks users to report any behaviour that differs from vanilla.
- *Here.* 1.6.4 generates serially and deterministically, and the port compares worlds byte for byte, so only the
  pure stages may move: that is round 2's perf-layer (terrain, height map and sky light on workers; region read-ahead
  and write-behind zlib). Population stays serial: it reseeds `World.random`, cascades into neighbours and
  schedules ticks whose ids order equal-time ticks (section 4). Threaded lighting is ruled out: the 32768-entry queue
  and its overflow decide the light values. Vectorised noise was studied in round 3 and left (9.4).

**FerriteCore** (malte0811/FerriteCore, **MIT**). Memory, not speed: block-state neighbour tables replaced by one
indexed map per block (about 600 MB saved in a large pack), property maps stored the same way (170 MB), multipart
model predicates and model instances deduplicated (300-400 MB, 200 MB), duplicate strings in model resource
locations removed (300 MB), shared shape caches.
- *Here.* None of these structures exist in 1.6.4 or the port: a block is an id plus 4 bits of metadata, the block
  table is generated and static, and there are no baked JSON models. The one analogue is the string lesson:
  `NbtCompound::get(&str)` built a `JString` key (a heap allocation) for every lookup. It no longer does (10.3).

**ImmediatelyFast** (RaphiMC/ImmediatelyFast, **LGPL-3.0**). Client: immediate-mode draws (entities, block entities,
particles, text, GUI / HUD) go into large batched buffers with fewer state changes and uploads; maps are drawn from a
texture atlas instead of one upload per map; the HUD and text have targeted rewrites. The README reports 2-4x fps
with 1000 entities and 5-6x with 930 maps on screen.
- *Here.* 1.6.4 is fixed-function OpenGL, and the port issues vanilla's call sequence. Round 3 already did the 1.6.4
  form of this (model parts replayed from display lists, as vanilla's `ModelRenderer.compileDisplayList` does).
  Text: vanilla and the port draw a glyph per `glBegin`; in a measured sandbox frame the whole GUI costs 0.07 ms, so
  batching it is not worth a pixel risk. Particles are already one tesselator draw per layer. Maps: the port, like
  vanilla, uploads 128 x 128 texels for every map drawn; uploading only when the colours changed is pixel-identical
  (candidate, 10.6). The rule for any batching here: GL calls may be merged only within a run where no state that
  affects the result changes, and in the same order, because blending is order-dependent.
- *Found on the way* (10.3): every block entity model, the chest item and the cape built their parts afresh each
  frame, and since round 3 each fresh part compiled a new display list and never deleted it. Fixed.

**Krypton** (astei/krypton, **LGPL-3.0**). The network stack, derived from Velocity and Paper: native compression and
AES-CFB8 (Velocity natives: libdeflate, OpenSSL), cheaper VarInt sizing and writing, a faster frame decoder, flush
consolidation (older versions: `ConfigurableAutoFlush`), small allocation savings.
- *Lesson.* Krypton keeps wire *compatibility*, not byte identity: its compressor (libdeflate at level 4) produces
  different bytes from vanilla's zlib. This port byte-compares packets and region files, so that half is excluded
  (as libdeflate / zlib-ng were in rounds 1-2).
- *Here.* 1.6.4 has no VarInt framing and no packet compression (only chunk data is zlib-compressed). The server
  already writes one buffer per connection per poll (flush consolidation by construction). Chunk-packet compression
  moved to workers in round 2's perf-layer. **Adopted** (10.3): a cheaper CFB8 with the same bytes (no 16-byte shift
  per byte; decryption in batches of independent blocks), shared by the server and the client, and the faster zlib
  that keeps the same bytes: zlib's own `UNALIGNED_OK` compile option.

**Dynamic FPS** (juliand665/Dynamic-FPS, **MIT**). Lowers the frame rate (down to none) when the window is
unfocused, hovered, hidden or idle, and can mute or pause toasts; the render loop keeps checking at 15 Hz so the game
reacts at once when focused again. **Adopted** as an option that is off by default (10.4).

**Better Block Entities** (EdeenMC/betterblockentities, **LGPL-3.0**; for Minecraft 1.21.6+, Sodium required). It
bakes static chests, signs, beds, bells, shulker boxes and decorated pots into the terrain mesh, and switches one back
to the vanilla block-entity renderer while it animates (`InstancedBlockEntityManager`: idle / immediate / waiting for
the section rebuild, then terrain again). `QuadLighter` emulates the entity shader's two directional lights on the CPU
(0.6 x the clamped dot products + 0.4) with one light-map value per quad. Its README advertises the visual change:
nicer smooth lighting and AO, block entities visible from much further away.
- *Parity analysis for 1.6.4.* Vanilla draws these with `TileEntitySpecialRenderer` after the entities, with
  fixed-function lighting (`RenderHelper.enableStandardItemLighting`) computed per vertex by the driver and
  interpolated in float, the light-map coordinates of the block (`getLightBrightnessForSkyBlocks`), only within 64
  blocks (`getMaxRenderDistanceSquared` 4096), and with the lid angle interpolated by the partial tick. Terrain
  sections are drawn earlier (pass 0), with 8-bit vertex colours and the mesher's brightness, out to the view
  distance. Baking would therefore (1) round the lighting to 8 bits before interpolation (off-by-one pixels),
  (2) draw block entities beyond 64 blocks unless every section were split by distance, (3) change the frame in which
  a chest switches between static and animated (the rebuild latency), and (4) cannot hold sign text, the enchanting
  book, the beacon beam, skulls with player skins or moving pistons. So baking cannot be pixel-identical.
- *What keeps parity:* removing the per-frame CPU work without changing a GL command. The display-list sharing of
  10.3 is that step: a chest now replays three compiled lists instead of compiling new ones; the next step would be a
  display list per block entity holding its whole static draw (the same commands, matrix operations included),
  rebuilt when its state changes, and only while it is within the vanilla 64 blocks.

### 10.2 Method additions

- **Probe phase `tnt`** (`perf_probe ... tnt`): a 9 x 9 x 9 cube of TNT on the ground 8 blocks east of the spawn, its
  centre lit, 300 ticks. The chain reaction, the crater and about 960 item / TNT entities are what explosions leave.
- **`crates/mc-core/examples/zbench.rs DIR [ROUNDS]`**: the region writes' zlib (level 6) over every chunk of the region
  files in DIR, in thread CPU, with a hash of all output bytes, so two builds of zlib can be compared for speed and
  byte identity.
- **Frame-log counters**: `#ticks` (ticks run in the frame), `#hidden` (a frame not drawn: the background cap),
  `#lists` and `#lists_shared` (model-part display lists compiled / reused).
- **Load.** Other agents' builds and this round's own mutation runs kept the machine between 0 and 100 %. The tables
  below give the interleaved runs whose load stayed at or below 11 %, and the minimum over all runs per side.

### 10.3 Adopted (each proven; commits on this round's branch)

| commit | change | source of the idea | why it is the same |
|---|---|---|---|
| 0edf569 | **Model-part display lists shared by geometry** (client). The block entity renderers (chests, ender chests, signs, skulls, the enchanting book), the chest item and the cape build their parts afresh every frame; since round 3 each fresh part compiled a new display list on first use and never deleted it (102 new lists per frame in the chest scene, about 190 000 per 16 s run). A part now reuses the list of a part with exactly the same boxes at the same scale. | ImmediatelyFast / Better Block Entities: remove per-frame block-entity work, keep the commands | The key is every bit `draw_boxes` reads (scale, positions, UVs, normals): equal keys compile equal lists. |
| ba0b797 | **Explosion rays read a block once** while the 0.3 steps stay in it, and skip re-inserting the position the previous step inserted. | Lithium `world.explosions.block_raycast` | Nothing changes the world during the rays; inserting an existing `JavaHashMap` key replaces the value only (no resize, no reordering). The f32 cost is computed in vanilla's order. |
| ba0b797 | **`NbtCompound::get` / `get_mut` by `&str` without building a `JString`**: `JavaHashMap::get_hashed` finds the node by `String.hashCode` and `equals`; a tree bin still builds the key. | FerriteCore's string lesson; Lithium `alloc.*` | The same node as `get(&JString::from(key))` (unit test with colliding, non-ASCII and equal-hash-prefix keys). |
| ba0b797 | **`World.entity_map` and the path search's node map on the fast deterministic hasher**. | Lithium `collections.*` | Both used `RandomState`, so their iteration order was already random per run; the order lives in `entity_order` and the search heap. |
| ba0b797 | **The tracker read `MCS_TRACK` from the environment per entity per tick** (a debug trace): now once per process. | (found in the profile: about 2 % of a busy tick) | A debug switch only. |
| 3cd8a4f | **`JavaHashMap` in a node arena.** A `Vec` per bucket (and new ones at every resize) became one arena of nodes chained by index, as Java chains `Node.next`; the map itself is one lazily allocated pointer. | Lithium `alloc.*`; FerriteCore's per-object overhead lesson | Buckets, chain order, the lo / hi resize split, the tree bins (the unchanged JDK 8 port) and so the iteration order are Java's: `oracle_hash_map` (order against Java, tree bins, 200 x 4000-op fuzz) plus a new content test against a plain map. A first version kept the arena inline: `Nbt` grew by 48 bytes and 195 server tests overflowed the 2 MB test-thread stack. Boxing it made `Nbt` smaller than before. |
| 3cd8a4f | **CFB8**: the shift register slides over a 32-byte buffer (no 16-byte shift per byte), and decryption encrypts the blocks of 32 known ciphertext bytes at once (AES-NI pipelines them). Shared by the server and the client (`mc_net::cfb8`). | Krypton (native AES-CFB8) | CFB8 by definition; the unit test compares it with the textbook loop for every piece size, both directions. |
| 8cb7300 | **zlib with `UNALIGNED_OK`** (`.cargo/config.toml` `[env]`): `longest_match` compares two bytes at a time. | Krypton's compression work, without its different-bytes libdeflate | zlib's own option finds the same matches. `zbench`: the same output hash over 155.7 MB of chunk NBT, 1.72 -> 1.55 s CPU per round (median of 3 interleaved pairs); identical regions and packet digests. |
| 349f0c9 | **NBT strings without a heap buffer** (`read_fully` reads straight into its result; `read_utf` decodes up to 256 bytes from the stack) and **the chunk loader borrows the lists it only reads** (it cloned the whole `Entities` list to test it for emptiness, `TileTicks`, `Items`, `SpawnPotentials`). | FerriteCore / Lithium `alloc.*` | The stream sees the same read requests (unit test with a 3-bytes-per-read stream); the lists are read, never changed; the same errors in the same order. |

### 10.4 The background frame cap (Dynamic FPS; not vanilla, off by default)

- `MC_BG_FPS=N` or `--bg-fps N` (1-60; 0 = off): while the window is unfocused the client draws at most N frames a
  second; while it is minimized it draws none, and the event loop runs the timer itself at the tick rate (a minimized
  window may get no redraw events). The game tick is untouched: 20 a second, at most 10 a frame, as vanilla's `Timer`.
- A frame that is drawn draws exactly what it would have drawn: only the number of frames changes. `--screenshot` and
  `--scene` runs ignore the cap (the screenshot oracle renders every frame); a scripted run's `shot:` step always
  draws its frame. Code: `crates/client/src/bg_fps.rs` (unit tests), `main.rs` (`pace`, `frame`, `about_to_wait`,
  `sync_frame_rate`).
- **Launcher**: the Play tab with the Rust port build has **Background FPS cap** (a check box and frames per second,
  15 by default), saved in `launcher.json` as `background_fps` and passed to the client as `MC_BG_FPS` (0 when off, so
  the launcher's own environment never leaks into an instance). Unit tests: an old `launcher.json` loads with the cap
  off; the client command carries the variable.
- **Measured** (a sandbox world, `MC_FRAME_LOG`, 15 s per state):

| state | cap off: frames / s | cap 15: frames / s | ticks / s (both) | process CPU in 15 s: off -> cap 15 |
|---|---|---|---|---|
| focused | 81.5 | 81.7 | 19.8-19.9 | - |
| minimized | 89.8 | **0** | 19.9 | 10.4 s -> 3.6 s (the integrated world's ticks remain) |
| unfocused | 49.0 | **14.2** | 17.4 (off) / 20.0 (cap) | 11.5 s -> **1.8 s** |

### 10.5 Proof

- testpar at 349f0c9: release **523 passed, 0 failed**; checked **523 passed, 0 failed**; release with
  `--features mc-server/perf-layer --features client/perf-layer` **526 passed, 0 failed**. Clippy clean with the
  default features and with `mc-server/perf-probe,mc-server/perf-layer,client/perf-layer,client/perf-probe`.
- Probe: region files (decompressed NBT and raw sectors) and per-tick packet digests identical in every run. Main
  against the final build directly: 16 interleaved runs of fly / back / tnt / save / busy / savebusy (2158 chunks).
  Along the way, each build against the previous one: 12 runs of the default phases (2170 chunks), 8 runs of tnt /
  busy / savebusy (637 chunks), 12 more of the six phases, 6 of fly / back / save for the zlib flag. The perf-layer
  build (off, w1, w2, w8, w2j7, w4j9) against main's core run: identical (2170 chunks).
- Screens: **85 / 85 at 0.000 %** after the display-list sharing, again after the arena map and CFB8, and with
  `MCR_CLIENT_FEATURES=perf-layer`. The chest, sign and skull scenes rendered 3 times each by the old and the new
  client: all screenshots byte-identical.
- Mutants `tests/mutants/R4_perf.py`: **13 of 13 killed** (explosion cache, `&str` lookups, the arena's split / unlink
  / append, CFB8 register and batch, the stream reads). The first run had one survivor (a prefix match on equal hash
  codes); the NBT lookup test now covers equal-hash prefixes ("", "\0", "\0\0") and kills it.

### 10.6 Gains

Server, CPU s of the tick thread, A = main (0edf569, the probe with the `tnt` phase) against F = round 4 (349f0c9),
interleaved, 8 rounds; the two rounds at 0-11 % load, and the minimum per side over all 8:

| phase | A (quiet rounds) | F (quiet rounds) | ratio | min A -> min F |
|---|---|---|---|---|
| fly (400 ticks, new terrain) | 10.41 / 9.92 | 9.27 / 9.31 | 1.10x | 9.92 -> 9.27 |
| back (chunks from the region files) | 8.16 / 7.42 | 5.75 / 5.92 | **1.33x** | 6.34 -> 5.58 |
| tnt (729 TNT, 300 ticks) | 1.88 / 1.94 | 1.52 / 1.51 | **1.26x** | 1.88 -> 1.47 |
| save (866 chunks) | 0.82 / 0.81 | 0.74 / 0.75 | 1.10x | 0.78 -> 0.74 |
| busy (1200 ticks, 330 entities, redstone) | 5.53 / 5.57 | 4.41 / 4.49 | **1.25x** | 5.17 -> 4.41 |
| savebusy | 0.43 / 0.42 | 0.39 / 0.39 | 1.08x | 0.40 -> 0.39 |
| gen (625 chunks) | 1.18 / 1.16 | 1.16 / 1.17 | - | - |

Profiles of one quiet run each (main at the start of the round, round 4 before the stream change): busy 4.11 -> 3.15 s,
back 5.45 -> 4.48 s. In busy the SipHash of the entity map (1.8 % of the samples) and the environment read (1.5 %)
are gone. In back, allocation and freeing fell from 24.5 % to 21.7 % of a phase that is 18 % shorter (1.34 -> 0.97 s),
and `JavaHashMap` work from 0.82 to 0.66 s.

Client: the chest / sign / skull scenes (`blocks1l` / `m` / `n`), world span median per frame, 3 interleaved pairs:
1.87 -> 1.12 ms (`l`), 2.02 -> 0.63 ms (`m`), 2.13 -> 1.83 ms (`n`, at 85-100 % load). The GL
list leak is gone (`#lists_shared` = 102 per frame in `l`: each was a new list before).

### 10.7 Not done, and what is next (ranked)

1. **zlib is still 36-42 % of fly and back.** The profile shows the hash-chain walk (`deflate.c:1484`, `1526`) and
   `INSERT_STRING` for every position of a match dominate, not the byte compare: an 8-bytes-at-a-time compare in a
   patched zlib would give little, and the lazy-match inserts are what decide the bytes. The pure answer is the
   perf-layer's workers (round 2), which already take chunk-packet and region compression off the tick thread.
2. **A display list per block entity** for the whole static draw (Better Block Entities' cost without its baking),
   with the 64-block distance kept per block entity; and `render_all`'s per-frame sort of every chunk key and the
   linear block-entity lookup per entity (`block_entity_render.rs`, now that D202 has merged).
3. **Lithium's `entity_raycast`** (`block_density`, about 10 % of an explosion tick) and the per-ray `JavaHashMap`
   inserts that remain 8 % of the TNT phase.
4. **Maps**: upload a map's texels only when its colours changed (ImmediatelyFast's map work, pixel-identical); a win
   only with many maps in item frames.
5. **NBT keys built from literals** (`NbtCompound::put`, 1.7 % of back) and the per-entity `tracker::current`
   allocation (1 % of busy).
6. Rejected this round: Lithium's `skip_air` (its documented deviation), `alloc.nbt` (key order is in the saved
   bytes), Krypton's libdeflate (different bytes), C2ME's parallel population and threaded lighting (order-dependent),
   Better Block Entities' baking (cannot be pixel-identical, 10.1), FerriteCore's structures (absent in 1.6.4),
   ImmediatelyFast's text batching (the whole GUI is 0.07 ms a frame).

## 11. Round 5 (2026-10-14): frame pacing and load time (the user's live-play report)

The report: live play felt very unsmooth (frame-time spikes), the average fps was lower than vanilla's, it got
better after a long time in a world and worse again after a settings or dimension change, and creating or loading a
world was much slower than vanilla. Method as before: `MC_FRAME_LOG` (wall time per frame, CPU per span), the
`perf-probe` sampler, `MC_SANDBOX_PLAY=fly` (400 ticks east through new terrain), interleaved A / F runs of
release + `perf-probe` builds (A = main at 84d41a2, F = this round), with the machine's load recorded per run (other
agents kept it at 60-100 %). Frame statistics are over the frames after the first world frame (+5).

### 11.1 Causes found

| cause | evidence (A) |
|---|---|
| **Meshing per tick in a 12 ms budget** (D181's accepted deviation). Every frame that ran a tick also carried 13-20 ms of `compileChunks` (the budget is checked after each call). Vanilla calls `compileChunks` once per frame in `GameRenderer.renderWorld`. | uncapped fly: frames with a tick median 25.4 ms, frames without 5.1 ms; `remesh` median 13.8 ms in tick frames; 364 of 2221 frames over 20 ms |
| **A live world meshed whole before its first frame** (`compile_all` on the loading thread, then every display list built in `Game::new`). Vanilla starts with every render chunk dirty and compiles them frame by frame. | new world: `compile_all` 6.8 s CPU, then 1.7 s of list uploads; first world frame at 12.9-16.5 s |
| **World creation saved serially**: NBT write + zlib of 625 chunks one after another, plus a clone of every chunk that was never used. | "Saving chunks" 1.8 s |
| **Lookups in the mesher**: a binary search of the render table per block, SipHash in the per-block `Block` bounds map (a fresh `RandomState` map per section) and SipHash of the sprite name per face. | about a third of `compile_chunk`'s samples (`select_unpredictable` / `binary_search_by` 16 %, SipHash 6 %, `Atlas::sprite`) |
| **Culling**: a hash entry per loaded section per frame. | `cull` 0.6-0.9 ms a frame |
| Not a cause: the timer (vanilla's `Timer`, at most 10 ticks a frame), vsync / `Display.sync` (as vanilla), the atlas animation (per-sprite subimages since D202), the lightmap (one 16 x 16 upload a frame, as vanilla), per-frame GL object creation (none found besides the meshing's own lists). | |

### 11.2 Changes

| commit | change | why what is drawn stays vanilla's |
|---|---|---|
| 013c79d | **`compileChunks` per frame with vanilla's limits** (`Game::update_chunks`, after `cull_chunks` in `render_world`): one call at frame rate "max" (`fpsLimit` 0); otherwise more calls while not done and `lastWorldRenderTime + 1e9 / getTargetFrameRate(fpsLimit)` is less than a second ahead and not passed. The tick only collects the dirty marks. | This *is* vanilla's per-frame work limit (`GameRenderer.renderWorld` / `updateCameraAndRender`); the deviation D181 accepted is gone. The picks are `take_next`'s, unchanged. Scenes are meshed whole at load as before (screens unaffected). |
| 013c79d | **A live world is meshed progressively** (`Game::new` marks every section of the loaded chunks dirty, as `reload()` does); only a viewed world (a scene) is meshed up front. | As vanilla: the terrain fills in near-first after the first frame. |
| 013c79d | **World creation compresses on up to 8 threads** and stores the chunks in the old order; no chunk clone. | `write_chunk_nbt` is `write_chunk(zlib_compress(raw))`; each stream depends on its bytes only. Region files and level.dat byte-identical (timestamp table and LastPlayed aside). |
| 013c79d | **MeshQueue**: the far pick computes visibility, distance and id once per section; the flags are kept per column (one hash lookup per column in `cull`). | Equivalence test against the `compare` loop (400 random queues with ties and invisible sections); the existing ordering / stagger tests. |
| 9c9b279 | **Mesher lookups**: `block_render_table::by_id` through an id-indexed table (the generator emits it), the bounds map as a small linear map, the atlas's name index on FNV-1a. | Same answers: `by_id` tested against the sorted search for ids -5000..9000; the maps are only looked up. Explore screenshot byte-identical. |
### 11.3 Proof

- Screens: **94 / 94 at 0.000 %** after each commit (013c79d, 9c9b279). The explore scene renders byte-identical
  screenshots with A, with 013c79d and with 9c9b279.
- testpar release at 013c79d: **540 passed, 0 failed**; testpar checked at 9c9b279: **540 passed, 0 failed**; clippy
  clean (`--all-targets`, with the default features and with `client/perf-layer,client/perf-probe`); client tests 188
  passed; `check_remesh.py`: REMESH OK (the torch's three neighbour sections re-meshed one tick later).
- A world created by F and by A (seed 4242): region files byte-identical but for the timestamp table, level.dat
  identical but for LastPlayed (`rawcmp.py` in the round's scratchpad; the comparison regcmp.py does plus raw sectors).
- No core change: the server's tick, the generator and the saved bytes are untouched.

### 11.4 Before / after (A = 84d41a2, F = 9c9b279; wall ms per frame; machine load per run in brackets)

| run | A | F |
|---|---|---|
| fly, frame rate max, no vsync, round 1 (63 % / 100 %) | p50 3.4, p95 26.4, p99 34.5, max 216; 323 frames > 20 ms | p50 5.7, p95 17.1, p99 23.0; 66 > 20 ms (one 1.6 s wall stall at 100 % load with 4 ms of CPU) |
| fly, max, round 2 (100 % / 100 %) | p50 7.8, p95 33.9, p99 41.2, max 433; 388 > 20 ms | p50 3.7, p95 12.8, p99 19.0, max 267; 33 > 20 ms |
| fly, balanced (`fpsLimit` 1, the default), quiet round (39 % / 37 %) | p50 8.6, p95 25.9, p99 34.4, max 337; 292 > 20 ms | p50 11.1, p95 16.0, p99 19.1, max 202; **12 > 20 ms** |
| new world, first frame with the world (39 % / 37 %) | 11.1 s (terrain 1.4 s, saving 1.1 s, meshing + lists 8.2 s) | **3.1 s** (terrain 2.2 s, saving 0.45 s); the terrain fills in after it, near sections first |
| loading the save, first world frame (23 % / 15 %) | 10.4 s; p99 27.9, 92 frames > 20 ms | **1.2 s**; p99 16.0, none > 20 ms |
| loading the save at 100 % load | 32.3 s | 5.6 s |
| `compile_all` of the explore scene (CPU, 3 interleaved pairs at 100 %) | 4352 [3858-4909] ms (013c79d) | 2769 [2693-3081] ms |

The median frame of F is sometimes higher than A's: A did no meshing at all in a frame without a tick (and 13-20 ms
in a frame with one); F spreads vanilla's per-frame share over every frame. At "balanced" vanilla's own rule fills a
frame with meshing up to 1/120 s after the last world render while sections are dirty, so frames are about 11-14 ms
then (vanilla does the same). Vanilla 1.6.4's dedicated server (zulu8, same seed, 88 % load) prepares the spawn area
in 4.5 s; the port's generation of the same 625 chunks takes 1.4-2.5 s, so creating a world is now faster than
vanilla's.

### 11.5 Rejected, and what is left (ranked)

- **Rejected: a section-neighbourhood cache for the mesher** (`SectionView`: the 20^3 cells round a section copied
  on first use, with an equivalence test against the map view). Six interleaved pairs: 1588 vs 1639 ms minimum: no
  gain over the window lookups. Not committed.
- **Left 1: the sandbox world ticks on the main thread.** Vanilla's integrated server has its own thread; here
  `simulate` (chunk generation, two a tick; scheduled ticks, light, entities) is in the frame: tick frames are 2-15 ms
  longer (median 2.2 ms, p99 ~10 ms). Moving it needs a server thread with chunk snapshots for the renderer; the
  perf-layer's terrain workers (`--features client/perf-layer`) take part of the generation off the tick.
- **Left 2: one far section a frame at "max"** costs 1-10 ms (AO tesselation); the faster mesher shortens it, the
  rule (vanilla's) stays.
- **Left 3: sections outside the render window are meshed** at short / tiny view distances (the sandbox keeps a
  17 x 17 area loaded; the window is 9 or 5 columns wide). They are picked after every visible one, so they cost CPU
  only after the window is done. Restricting the queue to the window would follow vanilla's torus more closely.
- **Left 4: entities** are 20 % of a flying frame (vanilla's call sequence: items as immediate-mode cubes, models).

## 12. Round 6 (2026-10-15): chunk-load storms on the client, several exploring players on the server

The goal (the user's words): "beautifully blazingly fast chunk rendering and server performance utilizing our rust
core, while maintaining 100% gameplay parity". Method as before, on the user's 32-thread PC; the GCP VM was not needed.
Other agents' test runs loaded the machine (0-100 %) for most of the session: the load before each run is recorded, the
A / B runs are interleaved, and only the rounds at moderate load are quoted as gains. Benchmark worlds and logs:
`D:/mc-offload/r6/`.

### 12.1 Method additions

- **Probe phase `crowd`** (`perf_probe crowd --crowd N [--crowd-speed S] [--fly T]`): N creative players log in at the
  spawn and fly outwards, each along its own direction, at S blocks a tick (default 1, a sprint-flight), 40 blocks up,
  for T ticks (default 400): N chunk-load storms at once on one server.
- **Client chunk-load storm** (scratchpad `rstorm.sh`): `mc_serve --view 10` (441 chunks per player) with a fresh
  world, the Rust client joins (`--connect`), `/tp`s 4000 blocks away and back (`--do`); `MC_FRAME_LOG` records the
  frames. New frame-log counters: `#dirty` (sections left in the dirty queue at the end of the frame) and
  `#ahead_used` / `#ahead_refused` / `#ahead_late` (12.3). The fill time of a storm is the time from the queue rising
  above 1000 to it falling below 100.
- `stress.py` takes probe arguments from `MC_STRESS_ARGS` (e.g. `crowd save --crowd 8`).

### 12.2 Profile (main = 235e770 + the probe phase)

**Client, the storm at the default frame limit ("balanced", `fpsLimit` 1).** The frame is vanilla's: `compileChunks`
calls until 1/120 s after the last world render. A call is the dirty sections within 16 blocks plus the single best far
one, so in a storm each call is one far section. Main-thread cost per far section: **compile 1.4 ms** (AO tesselation;
`RenderBlocks` port), **display-list upload 0.8 ms** (`glNewList` of the vertex arrays: the driver copies them),
`take_next` 0.2 ms (a pass over 7000 dirty sections). So the time limit admits 3-4 sections a frame: 86 fps, but the
dirty queue of a 4000-block teleport was **still not empty after 35-50 s** (all four runs of the faithful client). At
"max" (`fpsLimit` 0) vanilla's rule is one call a frame: one far section a frame, about 100 a second at 100 fps.
Entities were 0.5-1.7 ms a frame (about 100 mobs: the model display lists), clouds 0.3 ms.
**Client, sandbox flight** (`MC_SANDBOX_PLAY=fly:1`, new world, far): 212 fps, wall p50 3.9 / p99 13.2 ms; the frames
with a tick are 9.2 ms at the median because the integrated world (generation, population, light) ticks on the main
thread (round 5's open item 1).

**Server, `crowd` with 8 players** (CPU s of the tick thread for 400 ticks; tick median / p90 / p99 in ms):

| build | CPU | median | p90 | p99 |
|---|---|---|---|---|
| faithful core | 17.0 | 35.7 | 81.7 | 118 |
| performance layer (main) | 10.1 | 20.2 | 53.3 | 82 |

The vanilla tick budget is 50 ms: the core misses it in more than 10 % of the ticks. With the layer on, the profile of
the tick thread was: **zlib 28.5 %, all of it `ChunkHolder.sendChanges`' whole-chunk packet 51** (population next to a
chunk the players already have changes 64+ blocks of it in a tick, so vanilla resends the chunk; the client summary of
one storm counted 906 packets 51 against 267 batches 56), population 30 % (ore veins 17 %, liquids 7 %),
`schedule_tick` 12.6 % (1.5 M pending ticks: vanilla's unload leak, section 2), entity ticks 11.6 %, light 10.7 %,
CFB8 4 %.

### 12.3 Design (ranked by value; each keeps the output identical)

| # | change | expected gain | parity argument | status |
|---|---|---|---|---|
| 1 | **Meshes made ahead from verified copies** (client, layer): workers mesh the sections the next `compileChunks` calls will likely pick, from a copy of the cells a mesh reads; the main thread uses such a mesh only where the copy equals the world at the moment vanilla compiles | main-thread cost per section 0.77 -> 0.35 ms; storms fill in | the mesh is a pure function of what it read, and that equals the world now (checked cell array by cell array); the picks, their frame and their upload order are `take_next`'s, unchanged | done (12.4) |
| 2 | **Packet 51 compressed on workers** (server, layer), as round 2 did for packet 56 | -32 % of the tick thread with 8 players | the bytes compressed are taken at the vanilla moment; the same zlib; the packet is encoded into its reserved place in every receiver's stream before anything reads it | done (12.4) |
| 3 | **Ship the layer**: build `mc_serve` and `mc-client` with `perf-layer` for players (`package_friend.py`, the launcher's build, `play-sandbox.bat`) | everything in rounds 2-6 that runs on workers (here 1.7-2.5x on the server) | the layer has passed the whole suite with it on in every round; it stays off in the default test build | proposed: the user's call (D190's tiers) |
| 4 | **The integrated world on its own thread** (sandbox): vanilla's integrated server has one | tick frames 9 -> 4 ms, p99 21 -> 13 ms in a flight | a server thread with chunk snapshots for the renderer; large (Game owns the world) | next |
| 5 | **Pending-tick set with time buckets**: 1.5 M ticks in a `BTreeSet` + dedupe set + chunk buckets | most of `schedule_tick`'s 12.6 % | the order is (time, priority, id): a map of time to small sets keeps it | next |
| 6 | Per-connection CFB8 and socket writes on threads | 4 % with 8 players, grows with more | per-connection order kept by one queue each | later |
| 7 | Display-list upload (0.8 ms a section) | - | vanilla's `glNewList` of client arrays: the command stream is what the screenshot oracle compares; not touched | rejected |

### 12.4 Changes (each proven)

| commit | change | why it is the same |
|---|---|---|
| dd8d743 + this round | **Packet 51 on the zlib workers** (`deferred.rs`): `holder_send_chunk_deferred` takes the chunk's bytes (`data::chunk_packet_parts`, the same `write_chunk_data` call) at the vanilla moment, queues one compression job and reserves the packet's place in the stream of every receiver of the holder (not those still waiting for the chunk itself, as `holder_send`). `resolve_deferred` encodes each job once and copies the bytes into every place. Deferred packets 56 and 51 share the mechanism (`DeferredPacket`). | Same input bytes, same zlib at level 6, same place in each stream; between ticks (log tick pinned) the packet is sent inline as before. |
| a61bb60, c5b6631 | **`mesh_ahead.rs`** (client, layer). `MeshInput::capture` copies the 3 x 3 columns of a section (present or not, height map, biomes) and their sections `sy-1..=sy+1`; a worker meshes from the copy through the same `compile_chunk_in` over a bounded `ChunkMapView` (`ViewBound`: a read of another column or section sets `escaped`, and the mesh is dropped). `MeshQueue::likely_next` guesses the next picks (`DirtyChunkSorter`'s order); `MeshQueue` logs every marked section and the guesses for them are dropped (a hint). At a pick, `MeshAhead::take` uses a mesh only if the settings are the same (`Arc::ptr_eq` of the atlas and colour maps, fancy, AO, sky), nothing escaped and `MeshInput::matches` (every array equal); a job not done yet is dropped (the main thread never waits for a worker); the workers run below normal priority. With the meshes made ahead each `compileChunks` call is its own (no grouping): the time limit is checked after every call, as in vanilla. | The mesh is a pure function of the values it read; they are equal to the world's now, so it is the mesh `compile_chunk` would make now. Unit test `a_copy_meshes_as_the_world_and_notices_changes`: 1744 sections of a generated, lit spawn area (its border columns too) with three graphics settings mesh byte-identically from their copies, no read escapes; every kind of change inside the copy is noticed, changes outside are not. |
| 042ba10 | client `perf-probe` build: one signature for `GetCurrentProcess` (the merge of D231-D234 broke `clippy -D warnings` with that feature) | no behaviour |

### 12.5 Proof

- `verify.py 042ba106` (default features): **1372 passed, 0 failed** (checked + release), clippy clean.
- testpar release with `--features mc-server/perf-layer --features client/perf-layer`: **691 passed, 0 failed**.
- clippy `--all-targets -D warnings` clean with `mc-server/perf-probe,mc-server/perf-layer,client/perf-layer,client/perf-probe`.
- Server determinism (`stress.py`, `MC_STRESS_ARGS="crowd save --crowd 8"`, reference = the faithful core):
  **identical** in all 5 layer configurations (off, w1, w8, w2 + jitter 7, w16): 3802 chunks, decompressed NBT and raw sectors, and the per-tick digest (every byte sent to the 9 players, `World.random`, counts).
- Screens: `screens.py all` (default build): **138 / 138 scenes identical** (134 at 0.000 %, the 4 outline dumps with 0 different blocks), and the same 138 / 138 with `MCR_CLIENT_FEATURES=perf-layer` (scenes are meshed whole at load, so the meshes made ahead are proven by the unit test of 12.4, not by the scenes).

### 12.6 Gains

**Server, `crowd` with 8 players** (3 interleaved rounds; CPU s of the tick thread, tick ms):

| build | CPU | median | p90 | p99 |
|---|---|---|---|---|
| faithful core | 16.96 / 17.36 / 16.65 | 35.7 / 37.4 / 35.2 | 81.7 / 81.8 / 78.9 | 118 / 136 / 122 |
| layer, main | 10.11 / 10.26 / 9.92 | 20.2 / 21.3 / 20.3 | 53.3 / 53.9 / 52.8 | 82 / 89 / 83 |
| layer + packet 51 | **6.84 / 7.33 / 7.66** | **11.4 / 12.4 / 12.4** | **37.2 / 40.0 / 41.4** | **65 / 65 / 68** |

The layer with packet 51 is 2.4x the core and 1.4x main's layer; the p90 tick is inside the 50 ms budget.

**Client, the storm at "balanced"** (interleaved; the load before each run in brackets):

| run | core | layer + meshes ahead |
|---|---|---|
| round b4-3 (77 % / 35 %) | 84 fps, p99 17.8 ms; 41 139 sections in 31.6 s of meshing CPU (0.77 ms each); **the queue never emptied** (> 49 s) | 84 fps, p99 20.6 ms; 71 478 sections in 25.0 s (0.35 ms each; 21 292 made ahead, 620 refused, 48 late); **storms filled in 20.1 s (the join + first teleport) and 14.6 s** |
| round b3-2 (100 % / 100 %) | 60 fps, p99 83 ms, 18 692 sections, never emptied | 76 fps, p99 29 ms, 61 064 sections, filled in 22.0 s and 13.4 s |
| a quiet run (b1, ~20 %) | - | 90 fps, p99 18.0 ms, filled in 23.0 s and 15.3 s |

At 100 % machine load every client run had multi-second stalls (the main thread lost its core: CPU per frame stayed
at 15-50 ms while the wall time reached 0.5-3 s); those rounds are not quoted as gains.

### 12.7 Next (ranked)

1. **Ship the layer** (12.3 #3): the user decides; without it a player gets none of the worker-thread gains.
2. **The integrated world on its own thread** (12.3 #4).
3. **Pending-tick time buckets** (12.3 #5), then population's ore veins (17 % of a crowd tick: `set_block_in_chunk` per
   block; a chunk-window write path as round 2's rejected light window, with a fresh measurement).
4. On the client: a far pick costs 0.2 ms of `take_next` per call in a 7000-section queue: an incremental best-far
   structure (the `compare` order with the culling flags as keys) would make the calls nearly free.
5. Not reproduced, found on the way: a remote mineshaft cart panics the client's scene-entity builder ("scene entity
   kind minecart is not ported", `scene_entities.rs:170`, caught by the frame's `catch_unwind`; three times in each
   storm run of seed 4242).

## 13. Round 7 (2026-10-15): pending ticks in time buckets, the far pick from columns, ore veins

The three items round 6 left (12.7 #3, #4 and the ore-vein remark). All three are pure data-structure or loop changes
with the same observable order; none is behind `perf-layer`. Benchmark worlds and logs: `D:/mc-offload/r7/`. The
machine was shared with other agents' test runs (load 0-100 % between my runs): the pairs quoted are the ones run at
load below 15 %, interleaved A B A B; CPU time is the tick thread's (`QueryThreadCycleTime`).

### 13.1 Pending block ticks (`crates/mc-core/src/pending_ticks.rs`)

**Profile (A = main 642b674, `crowd --crowd 8`, 1.57 M pending ticks at the end).** `World::insert_tick` 8.7 % of the
tick thread (the `BTreeSet<OrderedTick>` insert 2.5 %, the `ticks_at` hash entry 2.4 %, its rehash 4.5 %, a `Vec<i32>`
allocated per position, the per-chunk `BTreeSet` copy of every tick), `doScheduledTicks`' pops 1.6 %: 10.3 % in all.
(`schedule_tick`'s 13 % inclusive in section 12.2 includes the liquid-fall features' immediate ticks that call it.)

**The structure** (`PendingTicks`, replacing `ticks`, `ticks_at`, `ticks_by_chunk`, `wild_tick_priority` of `World`):

- the order is a `BTreeMap<time, TimeBucket>`; a bucket is a few priority groups (ascending by `priority - other.priority`
  in `int`), each a `VecDeque` of slab handles in creation-id order. A new tick has the latest time and the highest id
  so far, so it is an append; the first tick is the front of the first queue. An id that is not the highest (never
  taken by the callers, tested) is placed by `partition_point`.
- the ticks live in one slab (48 bytes: the `TickEntry`, the id, the links); every chunk has a doubly linked list of its
  ticks (creation order) and the hash set of its positions (`(y, z & 15, x & 15)` -> the blocks with a pending tick, one
  inline block in almost all cases). The hash set is now one small table per chunk next to the chunk being populated,
  not one table of 1.5 M positions; `chunk_ticks` (chunk saves and unloads) merges the four chunk lists and sorts them
  by `compareTo` as before, and the `debug_assert` against the full filter is kept.
- the hash-set semantics are the old ones, quirks included: `insert` refuses a tick when an equal block is there
  (`Block.areEqual`: the repeater / torch / comparator pairs); the restore path (`restore_scheduled_tick`) adds to the
  ordered set whatever the hash set says; a pop removes the first equal block entry of its position, which need not be
  its own.

**Faithful core or layer: the core.** It is a pure data-structure change: the same ticks leave in the same order, the
same ones are refused, a chunk save writes the same list. No thread, no timing, no approximation, so it does not need
the layer's switch, and every build (the default test build, the oracle tests) runs it. A layer-only structure would
leave the default build with 1.5 M-entry `BTreeSet`s and would double the code to keep correct.

**Wild priorities.** `compareTo` subtracts two `int`s, so with priorities more than 2^31 apart it is not a total order
(only crafted saves reach it; `wild_priority()` was the flag already). A Java `TreeSet` then orders such ticks by the
shape of its red-black tree, which neither the old `BTreeSet` nor this structure reproduced; this one orders by the same
comparator, groups by priority, and chunk saves skip the lists as before. Not a change in anything the oracle can see.

**Proof.**
- Unit tests in the module against a verbatim copy of the old structure (the `BTreeSet`, the position map, the
  per-chunk sets): 24 random sequences of 6000 operations (schedule with dedupe, restore without, pop up to 1000 at a
  time with the time limit, queries of the first tick, the length, the full order and the chunk lists merged back by
  `compareTo`), the same with priorities up to 2^30 - 2, with ids in a shuffled order, and a 60 000-tick backlog drained
  1000 a tick. The blocks are the repeater / torch / comparator pairs, water and lava pairs and air.
- The full oracle suites (the Nether, End, tick, redstone, piston, fire, TNT, leaf, soak ...) read `scheduled_ticks()`
  every tick: `testpar` release `-p mc-server -p mc-core`: **414 passed, 0 failed**.
- Determinism stress (`stress.py`, `MC_STRESS_ARGS="crowd save --crowd 8"`, reference = main's faithful core,
  `MC_PERF_LAYER=0`): **identical** in all 5 layer configurations (off, w1, w8, w2 + jitter 7, w16): 3802 chunks,
  decompressed NBT and raw sectors (the saves write the pending ticks of 3802 chunks from a world with 1.5 M of them) and
  the per-tick digest of every byte sent to the 9 players.

**Gains** (`crowd --crowd 8`, quiet pairs A / C):

| | A (main) | C (this) |
|---|---|---|
| tick thread CPU | 6.79 s (load 11 %) | **6.26 s (6 %)** |
| median / p90 / p99 tick | 11.2 / 35.2 / 65.4 ms | 10.95 / 32.6 / 55.7 ms |
| `insert` + pops in the profile | 10.3 % | 2.3 % |
| peak working set (1.57 M ticks) | 690 MB | **488 MB** |
| `gen` phase (625 chunks), minimum of 10 | 0.693 s | 0.596 s |

Three more quiet pairs gave 7.73 / 6.55 and 7.07 / 6.62 s (A / the build without the vein change) and 6.61 / 6.14 s (A / C): **7-8 % of the crowd
tick, 14 % of generation, 200 MB less memory**. The rest of `schedule_tick`'s 11.5 % is the liquid features' immediate
ticks (`flowing_liquid_tick`), not the set.

### 13.2 Ore veins (`VeinFeature::place`)

Veins are 14-19 % of a crowd tick and 33-40 % of `gen`; of that, `set_block_with_metadata` (height map, `liquid_on_added`,
`check_light`) is more than half and is shared with every block placement. The loop itself: `RangeInclusive`
iteration 3.6 % (an `is_empty` per step), the cell test, `get_block` (a cache miss on the section array).

Done: plain `while` loops and the loop-invariant parts of the test hoisted (`dx * dx` once per x, `dx2 + dy * dy` once
per y): the same double operations in the same association, so the same cells in the same order, the same draws
(`next_float`, two `next_int_bounded`, one `next_double` per sphere, untouched). Measured: the `RangeInclusive` frames
vanish from the profile, `gen` 0.608 -> 0.596 s (minimum of 10): **about 1-2 %**, inside the noise.

Tried and dropped: also computing the y and z squares once per row / column of a sphere's box (a division per cell
removed). Bit-exact (the same `f64` operations on the same operands), but `gen` was 0.602 s: no gain, so not kept. The
loop's self time is the cache-missing read of the section array and the branches, not the divisions. The remaining cost
is `set_block_in_chunk` + `check_light` per placed ore block, which is vanilla's order of light updates and block
callbacks; a chunk-window write path was already rejected in round 2 (8.5) and a fresh look does not change that: ore
placement interleaves with `liquid_on_added` / `schedule_tick` of the neighbouring population steps.

### 13.3 The client's far pick (`crates/client/src/mesh_queue.rs`)

`MeshQueue` kept `dirtyChunks` as a `Vec` and scanned it whole in `take_next` (every `compileChunks` call) and in
`likely_next` (every frame, the layer's guess for the meshes made ahead), and rebuilt the list with a hash lookup per
section after each call.

**Now** the dirty sections are kept by chunk column (`Column`: a 16-bit mask of the dirty sections, the `seq` each was
marked with; a hash from `(x, z)` to the column). `seq` is the section's place in vanilla's list: the list's order is
the order of the marks, and removing sections keeps the others in order, so "the list" is the sections sorted by `seq`.

- *Near sections* (distance at most 16 blocks): at most 5 x 5 columns round the camera; each section's `float`
  distance is computed as before; they are sorted by `seq` and then by `compare`, exactly the stable sort the scan fed.
- *The best far section* (visible before invisible, then the nearer, then the lower id, a tie to the one marked later,
  as the scan's "last replacement wins"): the columns are visited ring by ring round the camera's column; a ring `r` can
  hold no section nearer than `(16 r - 8)^2` (the column's centre is at least `16 r - 8` blocks away along the ring's
  axis and the `float` operations are monotone), so the search stops at the first ring whose bound is *greater* than the
  best distance found (a tie must still be examined: a test pins the case where the bound equals the best and the
  farther section has the lower id). Visible sections first; if none is found within 12 rings (or the bound never
  stops the search), every column is offered, visible or not. `force`, a non-finite or huge camera (over 10^6 blocks)
  take the old scan over the sections in `seq` order (`take_next_scan`, kept as the reference).
- `likely_next` (a hint, but kept exact): the same ring walk collects visible sections until the `n` nearest are certain.

**Faithful core or layer: the client's faithful code.** The picks are `take_next`'s, the frame they happen in is the
same; the structure only finds them faster. No timing or thread dependence.

**Proof.** `the_column_search_is_the_scan`: 300 random queues (window of 1-40 slots so that ids alias, up to 30 chunks
span) with 80 random operations each (marks, block / chunk notifications, culls with a changing visibility, takes),
cameras on section centres (exact distance ties), anywhere, 5000 and 2 * 10^6 blocks away, with NaN and 10^9; the
results of the column search and of the plain scan (`scan_only`) must be equal `(sections in order, done)` after every
take, and so must the dirty lists. 5000+ picks. `a_tie_with_the_next_ring_is_not_cut_off`, `the_guess_is_the_sorted_prefix`
(five cameras, n up to 500), and the older `the_far_pick_is_the_compare_loop`. Mutants (bound `16 r` instead of
`16 r - 8`, the stop at `>=`, a narrower near reach, the tie to the earlier mark) are all killed.

**Gains** (queue of 8464 dirty sections = a 23 x 23 column storm, `cargo test -p client pick_cost -- --ignored`):

| call | scan (old code) | columns |
|---|---|---|
| `take_next` | 95 us | **1.5 us** |
| `likely_next(40)` | 132 us | **5.2 us** |

(The 0.2 ms of section 12.2 was the same scan in a real frame, with cold caches.) Per frame in a storm at the balanced
limit: 3-4 picks + one guess = 0.4-0.7 ms of a 11.6 ms frame; now below 0.02 ms.

### 13.4 Gates

- `verify.py 9aaa81ec`: **1412 passed, 0 failed** (checked + release), clippy clean.
- testpar release `-p mc-server -p client --features mc-server/perf-layer --features client/perf-layer`: **538 passed, 0 failed**.
- clippy `--all-targets -D warnings` clean with the default features and with
  `mc-server/perf-probe,mc-server/perf-layer,client/perf-layer,client/perf-probe`.
- `screens.py all`, `MC_NO_FOCUS=1`: 140 scenes, **136 at 0.000 %, the 4 outline dumps with 0 different blocks**.
  With `MCR_CLIENT_FEATURES=perf-layer`: 135 at 0.000 %, the 4 outline dumps identical, and **`nv_day` at 0.061 %
  (max channel difference 1) in that run**. Found on the way and **not caused by this round**: with the layer, `nv_day`
  (night vision, torches) is not deterministic. Eight renders each: round 6's layer client (`D:/mc-offload/r6/binCL`,
  before any change of this round) 0.000 % five times, 0.061 % twice, 1.240 % once; this round's layer client 0.000 %
  six times, 0.061 % once, 1.240 % once; round 6's default client 0.000 % ten times out of ten, and this round's default
  client 0.000 % in the full run. So a worker-thread path of the client layer (a one-level difference over 0.06-1.2 % of
  the pixels, in a scene with torch particles) is not bit-stable; round 6's single run happened to be clean. To be
  chased in its own slice (bisect the layer's client features with `nvloop`-style repeated renders).
  **Resolved 2026-10-15** (decision perf-nvday): not the layer. The scene harness pinned the animation only inside the
  first frame, so ticks run before it (more likely under CPU load, which the layer's threads add) stepped the torch
  flicker's `Math.random()`. Pinned right after `Game::new`; 30/30 layer renders identical under load.

### 13.5 Next (ranked)

1. Ship the layer (12.3 #3): still the user's call.
2. The integrated world on its own thread (12.3 #4).
3. Population is now the tick's largest block (`populate_chunk` 33-37 % of a crowd tick): ore veins are mostly
   `set_block_in_chunk` + light; liquids (`flowing_liquid_tick` from the liquid-fall features, 9 %) and
   `update_light` (9 %) are next. Both are order-sensitive (vanilla's neighbour-update and light-queue order).
4. Per-connection CFB8 and socket writes on threads (12.3 #6).


## 14. Round 8 (2026-10-17): occlusion culling that changes no pixel (slice C1, client)

The user's request: take the culling of two popular mods (EntityCulling, MoreCulling), make it the fastest possible, as a launcher
option that is on by default, with one hard constraint: **no pixel may change**. The note with the research, the licences and the
rejected features is `docs/decisions/pending/c1-occlusion-culling.md`; the code is `crates/client/src/occlusion.rs`.

### 14.1 What was adopted and what was rejected

- **EntityCulling / OcclusionCulling (MIT)**: the idea of testing an object against the opaque blocks between the eye and it. Its test is
  approximate (sample points, rays that may start inside walls, `float` casts), so here it is a *proof*: see 14.2. Its thread and its
  per-cell result cache were not needed: the test is about 1 us per object, computed every frame (nothing stale to prove safe).
- **MoreCulling (GPL-3.0)**: every feature there removes faces or objects the original draws (leaves between leaves, the backs of item
  frames and paintings, sign text, clouds, rain, beam, powder snow). None is provably pixel-identical: all rejected.

### 14.2 The test and why it is exact

The terrain is drawn first. Model parts that lie wholly behind drawn, opaque, eye-facing terrain quads fail the depth test in every
fragment. The test (`Query::is_hidden`): the eye is the inverse of the frame's model-view matrix (third person, bobbing, the nausea
wobble included); an integer plane between the eye (>= 0.5, the near plane) and the parts' bounds (a depth-buffer margin) whose
footprint (hull of the bounds' corner images, 0.02 wider) is covered cell by cell by **whole-cell opaque quads facing the eye**
proves the bounds hidden. The quads are read from the sections' own layer-0 vertex buffers when their display lists are made
(`FaceMasks::scan`: winding, whole unit square, the texture rectangle opaque in every frame of its sprite), so nothing stale, not yet
meshed, outside the render window, translucent, cut out or partial ever counts. A footprint across a 1024-block render-region seam is
not trusted. A box no plane covers is cut where the best plane's coverage ends, up to 6 levels, within 3000 probes; whatever is not
proven is drawn.

**Dry, not skipped.** A first version left hidden objects out altogether and replicated the GL state a draw leaves. The randomized
differential test (14.3) found pixels that differed: the renderers keep **model poses in shared structs** (a roosting bat's pose is
stale input of the next flying bat, an attacking zombie's arm offsets reach the next zombie): vanilla's own behaviour, bug for bug. So a
hidden object's renderer now runs completely and only `Part::render` / `render_force_transform` (all model geometry goes through
`Part::call_list`) draw nothing, but still set the current normal and texture coordinate the list would leave. The shadow, the fire,
the name tag (visible through walls), the lead and the held items are drawn as before, which is why they need no bounds. Objects
dried: mobs (not the ender dragon) and bats, chests, ender chests, signs and skulls. Not dried: items and orbs, players, vehicles,
projectiles, frames and paintings, enchanting tables, spawners, beacons, portals, pistons.

### 14.3 Proof

- `screens.py all` with `MC_OCCLUSION_CULLING=on`: **214 scenes at 0.000 %** (212 old + the 12 new ones; the zoo scenes mask four
  boxes where the port already differs from the original with the culling off: a dying zombie, an enderman, a sign) and the 4
  outline dumps with 0 different blocks. With `MCR_CLIENT_FEATURES=perf-layer` (culling on by default there): 17 scenes (all new,
  plus `ents_states`, `ents_hostile`, `blocks1h`, `explore`, `forest`) at 0.000 %.
- **Differential test** (`MC_OCC_DIFF=N:seed:radius:vradius` with any `--scene`): N random cameras round the scene's, each drawn with
  the culling held back and working, the framebuffers compared byte for byte. **1810 cameras, 1810 identical, 37 990 of 105 286 objects
  dried** (the 12 scenes: window, corner, glass / leaves / fence / slab / stairs / bars / pane, chests and signs, F5, shadows, names,
  the 480-mob caves, open ground, two zoos of every eligible kind and state in 16 rooms).
- **State audit** (`MC_OCC_AUDIT=all`): after a dry and after a real draw of every eligible entity and block entity, from a reset
  baseline, the whole fixed-function state (capabilities, blend / depth / alpha / cull, current colour / normal / texture coordinates of
  both units, textures, matrices, lights, material, texture environment, client arrays) is identical; 98 scenes, thousands of draws.
- Unit tests (`occlusion.rs`: plane, step, wall, seam, near gap, face scan and winding, cut-out texture, matrix inverse, bounds;
  launcher: the option's default, flag and environment). Client + launcher 569 passed, `mc-server` + `mc-core` 620 passed,
  client with `perf-layer` 538 passed; clippy (default and perf layer) clean.

### 14.4 Measured (the PC's GPU, scene window 854 x 480, release, `MC_OCC_BENCH=200:7`: 7 alternating rounds of 200 frames, medians; the
world render only, `glFinish` after each frame; the GPU is the bottleneck here)

| scene | culling off | culling on |
|---|---|---|
| `occl_caves`: 480 mobs in rooms of a stone slab, camera above (411 in range, all hidden) | 3.91 ms (256 fps) | **1.45 ms (689 fps), 2.7x** |
| `occl_zoo`: camera in a room, 15 more rooms of mobs behind walls (149 tested, 56 dried) | 1.49 ms | 1.34 ms (-10 %) |
| `occl_open`: 462 mobs in the open (none hidden: the cost of the test alone) | 5.97 ms | 6.19 ms (+3.7 %) |

CPU side (the time the calls take, before `glFinish`): caves 1.09 -> 1.19 ms, open 1.84 -> 2.23 ms (462 tests at about 1 us, a
dry object still runs its renderer). Gains are on the GPU: a hidden mob's vertices are not submitted. One finding on the way: a second
`glGetFloat` of the matrix after the entities made the driver finish the queued draws (+3.4 ms of waiting in the open scene); the eye now
comes from the matrix the frame's frustum was made from (`Frustum::model`).

### 14.5 Not done, ranked

1. Players (skins, capes: model parts, so dry is exact; their name tags stay), enchanting tables, spawners, projectiles.
2. Items and orbs: not model parts, so they need the same switch in the tessellator draw (`Tesselator::end`).
3. A cheaper test for visible objects (cache the free column per eye cell), if a CPU-bound player machine shows the 1 us.
4. Culling the shadows / name tags is not possible without changing pixels (a shadow falls on terrain outside the object's pyramid; a
   name tag is drawn without the depth test).

## 15. Round 9 (2026-10-17): the chunk fill order of the performance layer (slice C2, client)

The user's report: with the performance layer new chunks appear in **strips**, like scanlines; vanilla fills in nearest first, round you,
looking-direction first. The note is `docs/decisions/pending/c2-mesh-order.md`; the code is `crates/client/src/fill_gate.rs` (the gate),
`mesh_queue.rs` (`Gate`, `release_held`), `mesh_order_log.rs` (the measuring log) and the launcher's "Chunk fill order" setting.

### 15.1 What vanilla does, and what the port already does

- **Which chunks come first (server).** `ChunkMap.trackNewLoadedChunks` puts a player's pending chunks in a *square spiral* round the player
  (legs of 1, 1, 2, 2, 3, 3 ... chunks); `ServerPlayerEntity.tick` sends the first 5 a tick (packet 56), dropping any that is not loaded
  (`ChunkMap.java:107-148`, `ServerPlayerEntity.java:207-224`). `mc_serve` and the integrated server port both literally
  (`mc-server/src/chunk_map.rs:325`, `lib.rs:841`). This is **not** where the strips come from, and the layer does not touch the order.
- **Which section is compiled first (client).** `WorldRenderer.compileChunks(camera, force)`: of the dirty list every section within 16 blocks
  (`squaredDistanceToCenter <= 256`) is compiled in the call, sorted by `DirtyChunkSorter`; of the farther ones a two-slot insertion keeps the
  single best, and it is compiled too. `DirtyChunkSorter`: **visible before invisible** (the `visible` flag `cullChunks` set from the frustum),
  then the nearer (3-D squared distance of the centres, `float`), then the lower `id`. The camera and the flags are read at every call, so a
  move or a turn re-sorts at once. `GameRenderer.renderWorld` calls it once a frame at frame rate "max", else in a loop until
  `1 / 120 s` (balanced; `1 / 35 s` power saver) after the last world render.
- **The port** (`mesh_queue.rs`, D181 / PERF 13.3): `take_next` is that function with the column search of round 7; the layer never changed
  what it picks (`the_column_search_is_the_scan`), only how many calls are merged and who makes the meshes. **The order the layer uses is
  vanilla's** (the brief's "make `take_next` use vanilla's priority" was already true).

### 15.2 Why strips (measured)

`MC_MESH_ORDER_LOG=<file>` (new, off unless set) logs every pick with the section's culling flag, every column's arrival, the camera's
column and every frame's wall time. Integrated world, `/tp` 6000 blocks away, view distance 8, layer on, ungated (`MC_FILL_ORDER=fast`): the
sections first compiled in each 250 ms are 29 columns = **one leg of the server's spiral** (first measurement: at 1.5 s the row z = +9 from
x = -8 to 8 and the tails of the columns x = +-8; at 1.75 s the row z = -7 and the column x = -9 ...). The cause is the *backlog*: with the
layer off the port meshes about 360 sections a second (17 s for the 361 columns of view 8), so chunks arrive faster than they are meshed, the
dirty list holds hundreds of columns and `DirtyChunkSorter` chooses among them: a disc, the visible half first. The layer meshes a 5-chunk
batch within a few frames, so the list is nearly empty at every pick and **the picture follows the arrivals**, leg by leg. Two more effects
of the empty list: (1) 94 % of the sections were first compiled while still flagged visible (new sections start `visible = true` and are
re-tested at most 16 frames later), against 46-59 % in vanilla, so *looking-direction first is lost*; (2) every arriving chunk marks its
3 x 3 columns, so a section was compiled 3.3 times while the ring grew round it (19 216 picks for 5 776 sections at the join of view 8).

### 15.3 The fill gate

A section that has **never been compiled** is *held* until no chunk column that `DirtyChunkSorter` would put before it is still to come. It
is released when its distance (3-D, centre to centre, the sorter's) is within `SLACK = 1.15` times the horizontal distance of the nearest
column not yet loaded that the frustum sees (a visible section), or, for an invisible one, when no visible column is missing and it is within
the same factor of the nearest missing column (an invisible section waits for every missing visible column, as vanilla's list does). Which
columns are "still to come": the square window of the radius the server was last seen to send, or one ring more than the farthest loaded
column while that grows (the first fill). A held section is **released at once** when the arrivals stop (no new section marked for 250 ms),
after 3 s, when it is within 16 blocks, and a section that was compiled before is never held (a block change). Released sections go into the
dirty list with the `seq` they were marked with, so the pick among them is `take_next`'s, unchanged; `the_column_search_is_the_scan` and the
other queue tests pass untouched.

- **Parity**: it only delays the first compile of a section, never drops or reorders one, and every section is compiled from the world as it
  is at its pick (as `compileChunks` does anyway). The picture once filled is the same: `screens.py all` with the layer, **221 / 221 at
  0.000 %** (217 scenes + 4 outline dumps with 0 different blocks). The gate exists only with the layer (`perf-layer` feature, layer enabled
  at run time) and in a remote / integrated game; the faithful client does not have it.
- **Switches**: `MC_FILL_ORDER=fast` is the old behaviour (the launcher's "Chunk fill order: Fastest"; the default is "Vanilla-like");
  `MC_CLIENT_MESH=vanilla` turns the client's half of the layer off for measuring (the server keeps its layer).
- **Cost on the main thread**: the scan of the window (at most 73 x 73 columns: a few thousand hash lookups and a sort) runs only while
  sections are held or were marked in the last second: about 0.1 ms.

### 15.4 Measured

PC, GPU free, 854 x 480, release build with `mc-server/perf-layer,client/perf-layer`, client render distance Far, server view distance 8 / 12 /
16, an integrated world (a fresh copy per run): join, then `/tp` to two far places (terrain generation included) and back to the spawn (chunks
from the region files); `MC_MESH_ORDER_LOG`. "t50 / t90 / t99": seconds from the teleport (the first chunk arrives 0.5-0.8 s later) until that
share of the sections has been compiled once. Median of 2 rounds x 2 far teleports (the "layer off" rows: 1 round, `MC_PERF_LAYER=0`, whose
server also generates slower; "client vanilla": `MC_CLIENT_MESH=vanilla`, only the client's half is off).

| view | order | t50 | t90 | t99 | frame p50 / p99 ms in the fill | fps in the fill | rank corr. with the client-vanilla order | spread of 24 consecutive columns (chunks) |
|---|---|---|---|---|---|---|---|---|
| 8 | layer off | 3.4 | 16.4 | 16.4 | 10.5 / 12.6 | 95 | 0.98 | 2.1 |
| 8 | client vanilla | 3.2 | 9.3 | 9.4 | 10.2 / 12.3 | 98 | - | 2.2 |
| 8 | old layer order (`fast`) | 1.5 | 2.8 | 3.1 | 10.1 / 12.2 | 99 | 0.92 | 3.3 |
| 8 | **new (default)** | 3.2 | 3.7 | 3.7 | 8.9 / 11.8 | 107 | 0.90 | 2.7 |
| 12 | layer off | 8.0 | 25.8 | 26.2 | 10.9 / 13.1 | 92 | 0.76 | 2.1 |
| 12 | client vanilla | 10.2 | 31.0 | 31.3 | 11.1 / 13.3 | 91 | - | 2.2 |
| 12 | old (`fast`) | 3.3 | 5.9 | 6.8 | 10.8 / 13.2 | 93 | 0.79 | 3.9 |
| 12 | **new** | 4.9 | 7.0 | 7.1 | 10.4 / 13.2 | 98 | 0.87 | 2.8 |
| 16 | layer off | 11.9 | 31.8 | 33.1 | 11.1 / 13.4 | 91 | 0.74 | 2.3 |
| 16 | client vanilla | 12.2 | 34.6 | 35.3 | 11.1 / 13.4 | 90 | - | 2.3 |
| 16 | old (`fast`) | 5.0 | 9.0 | 10.3 | 11.2 / 13.7 | 90 | 0.73 | 4.5 |
| 16 | **new** | 6.8 | 10.5 | 10.9 | 11.1 / 13.6 | 93 | 0.85 | 2.9 |

- **Time to filled**: 31-35 s with vanilla's meshing (views 12 / 16), 6.8 / 10.3 s with the old order, **7.1 / 10.9 s with the new**: the gate
  costs 0.3-0.6 s (+4 % to +20 %; at view 8 +0.6 s of 3.1). Join and revisit, where the chunks come only as fast as 5 a tick, take 2.9 / 6.2 /
  9.5 s in all of the three vanilla-like orders (the port's own mesher keeps up there, so its order there is the arrival order); new
  3.3 / 6.6 / 10.1 s (join) and 3.1 / 6.4 / 9.8 s (revisit).
- **Frames**: the same or better (fewer recompiles while the ring grows: p50 8.9 against 10.1 ms at view 8); the frame time p99 is the same;
  the steady frame rate is the same (120 fps at the teleport targets, 100 in the spawn area).
- **View first** (the share of the sections first compiled while flagged visible / invisible, and when, median and p90): view 12: vanilla
  46 % / 53 %, visible 4.0 s (p90 6.7), invisible 28 s (p90 33); old 94 % / 5 %, visible 3.2 s (5.7); **new 57 % / 42 %, visible 4.1 s
  (6.6), invisible 6.4 s (7.2)**. View 16: vanilla visible 5.7 s (9.8), invisible 25 s; new visible 5.8 s (9.1), invisible 7.7 s. What you
  look at is filled at vanilla's pace, the rest follows 1-3 s later instead of 25 s.
- **Radial**: the rank correlation of the order the columns were first compiled in with the order of the client-vanilla run is 0.85-0.87 at
  views 12 / 16 (old 0.73-0.79). The noise floor between two vanilla runs is 0.86-0.99 (view 8: 0.97-0.99, 12: 0.86-0.93, 16: 0.89), the
  old order against itself 1.00. At view 8 vanilla's meshing nearly keeps up with the arrivals, so its order there is nearly the spiral too
  (old 0.92, new 0.90).
- **Unit proof of the mechanism** (`the_gate_turns_the_spiral_into_a_disc`): a 21 x 21 window arriving in the server's spiral, five a tick,
  unlimited meshing: rank correlation of the first-compile order with the distance **0.937 without the gate, 0.985 with `SLACK`, 1.000 with
  slack 1; vanilla's pace (4 a frame) 1.000**. Slack 1 holds the window's corners to the end and releases 1684 sections in one frame; 1.15
  makes it 1067 (1.3: 837 and 0.953; 1.5: no gate left).

### 15.5 Proof and gates

`mesh_queue.rs`: `an_open_gate_is_no_gate` (200 random queues, 80 operations each: marks, culls, takes that compile what they take; with the
gate open before each pick, the picks, the `done` flags and the dirty lists equal those of a queue without the gate),
`a_closed_gate_holds_the_far_new_sections`, `the_gate_turns_the_spiral_into_a_disc`; `fill_gate.rs`: the scan (nearer columns to come, visible
against invisible, the growing and the confirmed window); launcher: the setting's default, the variable and the round trip. Release tests:
client + launcher 588 (with `client/perf-layer`), `mc-server` + `mc-core` 662; `screens.py all` with the layer 221 / 221 at 0.000 %; clippy
(default and perf layer) clean.

### 15.6 Not done, ranked

1. The window the gate expects is learned (a fill without a hint expects one ring more than has come). The integrated server could tell the
   client its view distance; a remote server cannot.
2. `likely_next` (the guess of the meshes made ahead) does not know the held sections, so they are meshed inline at their release: a release
   is a burst of up to 1000 sections. Giving the workers the held ones one frame early would turn the burst into a stream.
3. A section is still compiled again for each neighbouring arrival (3.3 times at the join of view 8 with the old order, 1.4 with the gate; 3.6 and 1.5 at view 12); a
   neighbour-aware release (wait for the 3 x 3 columns) could take it to 1.

## 16. Round 10 (2026-10-18): the Rust client against the original, like for like (slice Q19)

The user's report: in general the Rust client runs slower than the original on the same machine. The note is
`docs/decisions/pending/q19-client-perf.md`; the tools are `tools/scripts/perf_bench.py` (+ `perf_ab.py`, `perf_threads.py`, `perf_rips.py`) and
`tools/perf/PerfBench.java`.

### 16.1 Method

- **Same world, same path, same options.** One world (seed 4242) generated by the original client along the path (radius 15), copied afresh into
  each run; the integrated server in both clients; options: fancy graphics, smooth lighting, clouds, "Max FPS" max (`fpsLimit 0`, no
  `Display.sync`), no vsync, 1280 x 720, sound off. The path (`bench.rs` / `PerfBench.java` read one spec file): stand still 700-1500 ticks while the
  terrain fills, a 360 degree look-around with a pitch swing ("spin", 100-200 ticks), 400 ticks of flight east, 200 blocks, the view swinging
  ("fly"). The player flies without collision, pinned to the path after every tick.
- **Frame time.** The original: the frame hook (the toast's render) logs the wall time between frames and the main thread's CPU time
  (`ThreadMXBean`). The Rust client: `MC_FRAME_LOG` rows (wall, `cpu_total`, spans and `lap`s). Statistics per phase: average fps, 1 % low, p50 / p99
  frame time, histogram, CPU per frame. GPU time: `MC_GPU_TIMER=1` (`GL_TIME_ELAPSED` round the frame).
- **The machine is shared** (the user's PC with other agents' jobs): the same binary varies by +-15 % between runs. Only rounds that alternate
  (original, A, B, original, A, B ...) and their medians (`perf_ab.py`) mean anything.
- The original's integrated server fixes the view distance at 10 (`IntegratedPlayerManager`); the bench sets it by reflection for others. The
  server maximum is 15, so the user's "12 / 16" are not reachable: 8, 10 and 15 are the comparable values.

### 16.2 What was found

| # | cause | evidence | fix |
|---|---|---|---|
| 1 | `WorldRenderer::render_pass` drew **every section of the window**, ignoring `RenderChunk.visible` (vanilla `renderChunks`: `!layerEmpty[layer] && visible`; the port computes the flag exactly as `cullChunks` does, with the 1/16 re-test, and only used it for the compile order) | spin 372 -> 526 fps by this alone (the original 681); GPU busy 0.64 ms of a 1.9 ms frame, 640 x 360 not faster: the driver and the main thread, not fill rate | draw only visible sections (`render_pass` takes the flag) |
| 2 | **Two `glGetFloat` read-backs per frame** (`Frustum.getInstance()` in the cull and again in the entity pass). A read-back waits for every command queued before it: **0.8 ms of a 2.1 ms frame** (`#glget_us`), and the NVIDIA driver ran a second busy thread (570-700 ms/s, 46 % in nvoglv64; the main thread 60 % in ntdll hand-over) | skipping the read 29 of 30 frames (experiment): +50-90 % fps | the camera's matrices are mirrored on the CPU (`cam_matrix.rs`), see 16.3 |
| 3 | `glTexSubImage2D` of the unchanged 16 x 16 lightmap every frame (the original uploads when dirty, once a tick) | 0.28 ms a frame, which moved to the next sync point when removed | skip the data when identical (bind and parameters stay) |
| 4 | Per-frame hashing over the window: `chunk_counts` (the F3 counts, every frame), three `render_pass` walks, 10 816 slots at "Far" | count 0.10 -> 0.05, water pass 0.19 -> 0.05, terrain 0.12 -> 0.07 ms | the display lists are cached per slot (`Slot::lists`), kept in step by `replace` and `sort_chunks` |

Tried and dropped: a legacy `wglCreateContext` context instead of glutin's `wglCreateContextAttribsARB` (it removes the driver's worker thread, as in
the original's LWJGL, but was not faster: 382 vs 399 fps).

### 16.3 The CPU copy of the camera's matrices

The projection is `gluPerspective`'s matrix itself (the identity times it is exact: bit-identical to the read-back in every frame). The model-view is
the product of the hurt tilt, the bobbing, the portal wobble and `transformCamera`'s translations and rotations; `cam_matrix::{translatef,
rotatef, scalef}` make the GL call and apply the same product to a copy (in `f64`, rounded once) while the world camera is set up (`begin` at
`LoadIdentity`, `end` after `transformCamera`); `Frustum::current()` reads the copy, `Frustum::from_gl()` (the pipeline) remains for a frustum
that is not the world camera's. `MC_FRUSTUM_CHECK=1` compares the two at every use; `MC_GL_FRUSTUM=1` restores the read-back.

**Not bit-exact**: the driver's `glRotatef` rounds differently (its own sine and cosine): the model-view differs from the read-back by up to
1.2e-7 per entry (the planes by 8e-7), in 99.8 % of the frames in some bit. A section or an entity can change its visibility flag only if a
corner of its box lies within about 1e-5 blocks of a frustum plane, where the visible part is below a pixel (and the flag of a visible section is
re-tested only every 16th frame anyway). `screens.py all` is the proof (16.5).

### 16.4 Measured (PC, RTX 4060 Ti, 1280 x 720, release, server view 10, render Far, 3 alternating rounds, medians)

| | spin avg fps | fly avg fps | 1 % low (fly) | main thread CPU ms (fly) |
|---|---|---|---|---|
| the original | 610 | 492 | 111 | 2.00 |
| Rust before (read-back, no culling fix) | 372 | 334 | - | - |
| Rust, fixes 1, 3, 4 and the read-back (`MC_GL_FRUSTUM=1`) | 404 | 407 | 120 | 2.08 |
| **Rust, all four** | **800** | **638** | **165** | **1.18** |

(The first two rows are from different rounds than the third and fourth; the same-round comparison is original / read-back / all four:
610 / 404 / 800 spin, 492 / 407 / 638 fly.) The frame-time p99: 6.1 (original), 7.0, **4.4 ms** (spin).

### 16.5 Proof

`screens.py all`: **235 / 235 at 0.000 %** with the default build and **235 / 235** with `MCR_CLIENT_FEATURES=perf-layer`. Client + render-gl tests
on the VM: 564 passed (new: `cam_matrix` tests); clippy (default and perf layer) clean.

### 16.6 Not done, ranked

1. Meshing on the main thread (0.67 ms a frame while flying, 0.42 with the layer), entities (0.3 ms; 0.5 at view 15), fancy clouds (0.2 ms).
2. The view 8 and 15 tables with the fixes; the layer's A/B.
3. Making the CPU copy exact: replicate the driver's rotation rounding, or read the model-view once per frame without the stall (not possible
   with `glGetFloat`).
