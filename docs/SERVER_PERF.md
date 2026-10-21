# SERVER_PERF.md - Lithium, Phosphor and Krypton on the Rust server (plan SP0, 2026-10-19)

The user asked (2026-10-19) to port the parts of three server performance mods that fit our Rust server, in the code
and not as an extension: Lithium (CaffeineMC/lithium), Phosphor (CaffeineMC/phosphor-fabric) and KryptonReno
(404Setup/KryptonReno). Hard rule 1 limits what can go in. Every oracle golden must stay identical: packets, entity
states, `World.random` draws, saved files. A technique goes into the core only if it computes the same values in the
same order. Anything that changes behaviour goes to a mod: the server light mod (QUEUE row SL) or the mod system
(`docs/decisions/pending/item3-mod-system.md`). The research notes are in `docs/decisions/pending/sp0-research.md`.
`docs/PERF.md` holds the earlier rounds. Round 4 (PERF 10) already studied Lithium and the original Krypton and
adopted the parity-safe parts. This plan covers what is left, ordered by a fresh measurement.

## 1. Measured: where the server spends its tick now (main 92ba73cd, release + `perf-layer`, as the players' builds)

`perf_probe --profile crowd busy tnt` on the PC (Windows only, see 4). This is one profiled run, so the shares are
reliable but the absolute times are only indicative. The phases:
- `crowd`: 8 creative players fly outwards for 400 ticks, so it is an exploring server.
- `busy`: then 1200 ticks at night with mobs on and 16 repeater clocks. It reaches 2612 entities in 3817 loaded
  chunks with 9 players.
- `tnt`: a 9x9x9 TNT cube, 300 ticks, 3454 entities at the end.

| phase | tick-thread CPU | tick ms median / p90 / p99 / max |
|---|---|---|
| crowd (401 ticks) | 6.35 s | 10.8 / 34.1 / 60.0 / 89.8 |
| busy (1200 ticks) | 17.78 s | 11.7 / 20.4 / 45.2 / 97.8 |
| tnt (300 ticks) | 7.37 s | 18.4 / 43.6 / 75.9 / 138.2 |

Inclusive shares of the tick thread's cycles (sampler, 30 045 samples):

| hot spot | crowd | busy | tnt | where |
|---|---|---|---|---|
| entity ticks (`tick_entity_with`) | 16.8 % | **64.4 %** | **72.1 %** | `world/entities.rs` |
| - path finding (`find_path`; `neighbors` 10-15 %, `valid_node`, `blocking_type`) | - | **13.3 %** | **18.7 %** | `world/ai.rs` |
| - the whole-entity clone per tick (`tick_entity_with` -> `Entity::clone`) | 4 % | **9.9 %** | ~9 % | `entities.rs:679` |
| - entity queries (`entities_in_box`): target selectors 4.9 %, move collisions 2.9 %, cramming 0.8 % | 1.7 % | **8.7 %** | **9.2 %** | `world/explosion.rs:520` |
| - block collisions (`block_collisions_list`) | 1.6 % | 5.0 % | 4.4 % | `entities.rs:1238` |
| - the 64-block area check per entity (`is_area_loaded_box`: chunk-cache misses) | 4.3 % | 2.2 % | 0.6 % | `entities.rs:675` |
| entity tracker (`tracker_tick`) | 3.9 % | **13.9 %** | **12.6 %** | `mc-server/src/tracker.rs` |
| - `send_data_and_attributes` (clones the living part and the whole entity for every living entity, every tick) | 1.2 % | 5.0 % | 4.5 % | `tracker.rs:1749` |
| - `current` (a fresh `Vec` per entity per tick) + `SyncedData::update` | 0.6 % | 4.3 % | ~3 % | `tracker.rs:248` |
| `tick_chunks` (random ticks, the ticking-chunk `JavaHashMap` with identity hashes) | ~8 % | ~10 % | ~6 % | `world/tick.rs:163` |
| population (`populate_chunk`) | **39.7 %** | 1.1 % | 0.4 % | `populate.rs` |
| - ore veins (`VeinFeature::place`, 10.6 % self) | **21.5 %** | - | - | `feature.rs:66` |
| - liquids placed and ticked at once | 11.8 % | - | - | `world/liquid.rs` |
| lighting (`update_light`; `find_light` 6.0 %, `is_area_loaded` **4.7 %**, `get_light` 3.6 %) | **16.5 %** | 1.6 % | 1.3 % | `world.rs:2127` |
| CFB8 encryption of 26 MB on the tick thread (`netio.rs:128`; the probe's copy) | **7.1 %** | 0.6 % | 1.1 % | `mc-server/src/netio.rs` |
| allocator (`RtlAllocateHeap` + `RtlFreeHeap`, mostly from the clones) | 3 % | 9 % | 7.5 % | - |

What earlier rounds already removed: the chunk-map hashing, scheduled-tick collections, `JavaHashMap` allocations,
NBT key allocations, explosion rays, deferred chunk compression and CFB8 batching (PERF 5, 8, 10, 12, 13). The tick
is now dominated by **entity AI and the tracker** at steady state, and by **population and light** while exploring.

## 2. Candidates (each mod idea mapped to our code)

Gain = the measured share it can remove (estimate in brackets). Identical? = can it change an observable value, and
what proves it. Model = who ports it (Haiku for small, well-specified S items; Sonnet for slices; Opus reviews).

| id | idea (source) | applies to | expected gain | identical? / proof | size | model |
|---|---|---|---|---|---|---|
| SP1 | Tracker without per-tick clones and allocations; `current` into a reused buffer (Krypton `trackedEntityOpt` / `alloc.entity_tracker`, Lithium `alloc.entity_tracker`) | `tracker.rs` `send_data_and_attributes`, `current`, `tracker_tick` | busy/tnt ~4-6 % (of 13.9 %) | yes: the same values are read, only borrowed. Every packet suite + the probe digest | S | Haiku |
| SP2 | Chunk-presence memo: `is_area_loaded*` answers from a memo keyed by the chunk range and a chunk-set generation counter (Phosphor's two-entry chunk cache; Lithium `util.chunk_access`) | `world.rs:1599/1611`, `chunk_lookup.rs` insert/remove | crowd ~4 % (`update_light`'s 17-radius check), busy ~2 % | yes: a pure function of the loaded set, invalidated on every insert / remove. `checked` asserts each memo hit | S | Sonnet |
| SP3 | Path finding through a ChunkCache window: a section-pointer array for the search box, as vanilla's `ChunkCache.chunkArray`; no `Vec` per `neighbors` call (Lithium `ai.pathing`) | `ai.rs` `find_path`, `blocking_type`, `valid_node`, `neighbors` | busy ~5 %, tnt ~7 % (of 13-19 %) | yes: the world does not change during a search, and reads outside the window keep the present path. Mob suites + digest | M | Sonnet |
| SP4 | Entity tick without fresh allocations: the working copy is `clone_from`'d into a reused scratch entity, and the old map copy becomes the next scratch (Lithium `alloc.*`, `collections.entity_ticking`) | `entities.rs:679`, the `Clone` impls of `Entity` / `PathMob` / `Living` (hand-written `clone_from` that reuses `Vec` capacity) | busy ~5-7 %, tnt ~5 % (of the 9.9 % clone + allocator) | yes: equal values; the old-state semantics stay (others still read the map copy). Full suite + digest | M | Sonnet, Opus review |
| SP5 | Entity queries: one map lookup per candidate in `entities_in_box`, and per-section class groups (players; vehicles: boats and minecarts) kept as ordered subsequences of the section lists, for target selectors and vehicle collisions (Lithium `chunk.entity_class_groups`, `entity.fast_retrieval`, `collections.entity_filtering`) | `explosion.rs:520`, `entity_sections`, `get_collisions_as`, `target_goal_can_start` | busy ~4-6 %, tnt ~5 % | yes, if each group is the same subsequence in the same order. Unit test against a scan of the full list; target and collision suites | M | Sonnet |
| SP6 | Light fast paths (Phosphor `MixinChunkSkyLightProvider.propagateLevel` and `BlockStateLightInfo`): the six neighbour reads of `find_light` / the BFS from one section when the cell is inside it (local x/y/z in 1..14); opacity and emission from a flat `[u8; 4096]` table | `world.rs` `find_light`, `update_light`, `get_light`; `block_table` | crowd ~4-6 % (of 16.5 %) | yes: the same reads and the same queue (32768 cap, `< 17` cut-off) untouched. `oracle_light`, light fuzz vs the scalar path | S-M | Sonnet |
| SP7 | Per-connection CFB8 + socket write on a writer thread (Krypton / Velocity natives: crypto off the game thread; `packetProcessorOpt`) | `netio.rs` `write_out` / `flush` / `flush_player` | crowd ~7 % (26 MB to 8 players), grows with players | the bytes per connection are unchanged and stay in order (one FIFO each). Only the time a write leaves changes, and no oracle test sees it. `check_multiplayer.py`, join tests, `integrated_loopback`. Ships in `perf-layer` | M | Sonnet |
| SP8 | Ore veins: the `dz`-term table per step (one division per z, not per (x,y,z)) and the section pointer per column | `feature.rs:57-80` | crowd ~3-5 % (of 21.5 %) | yes: the same IEEE ops per value, computed once. `oracle_population`, `oracle_features`, `worlddefault` | S | Haiku |
| SPB | Bench on Linux: `perf_probe` with `CLOCK_THREAD_CPUTIME_ID` (sampler stays Windows-only), and the probe's `Cfb8` replaced by `mc_net::cfb8` | `examples/perf_probe/` | none (method): A/B runs move to GCP per the heavy-work rule | n/a | S | Haiku |
| later | Hopper and block-entity sleeping, hopper inventory caches (Lithium `block.hopper`, `world.block_entity_ticking.sleeping`) | `world/hopper*`, tile entity tick | unmeasured: needs a hopper-farm probe phase first | each kind needs a proof that its idle tick is a no-op (1.6.4 hoppers query item entities every tick at cooldown 0) | M | Sonnet |
| later | Redstone wire without duplicate reads (Lithium `block.redstone_wire`) | wire power calc | unmeasured: needs a wire probe phase | the `blocksNeedingUpdate` HashSet order must stay vanilla's | S | Sonnet |
| later | Encode a tracker packet once for all viewers (KryptonReno `trackedEntityOpt`) | `tracker_send` / `Net::send` | 0.3 % busy now; with 20+ players more | yes (the same bytes) | S | Haiku |
| later | Item-merge candidates by item kind (Lithium `experimental.entity.item_entity_merging`) | `item_tick` (2.7 % busy, 5.9 % tnt) | ~2 % tnt | the merge order is the query order: a filtered subsequence only | S | Sonnet |

## 3. Not in the core, and why

**To extensions or mods, because they change behaviour (the light fixes: the core extension `server-relight`, P7-14, SRL-1..4):**
- Phosphor's lazy, batched lighting (updates deferred until a region is read). The 1.6.4 BFS runs at the vanilla
  moment with a 32768-entry queue that can overflow. Mob spawning, grass and snow read light mid-tick, so a deferred
  result differs.
- Phosphor's correctness fixes: vertical skylight from neighbouring chunks, MC-196542-style source states, lighting a
  chunk only once its neighbours are loaded. **Shipped as the extension `server-relight` (P7-14, default off; it replaces
  row SL):** the vanilla engine runs untouched, and a bounded post-pass (`mc_core::relight`, Starlight's queues) repairs the
  stale light of every chunk with a loaded neighbourhood and resends it as non-full Packet51s, so vanilla clients see it.
  Measured SRL-4 (aws, release, 3 interleaved rounds, wall ms per tick): crowd (8 flyers, 400 ticks) mean 38.0 -> 46.7,
  p95 89.4 -> 101.5, sent 24.7 -> 34.9 MB (the resends); edit (4 dig/fill a tick, 600 ticks, the corrector's worst case:
  every height change queues the 3 x 3 chunks, budget 8 scans + 2 re-seeds a tick) mean 0.96 -> 8.7. A clean scan costs
  0.54 ms, a re-seed 0.92 ms; the vanilla clients (`check_server_relight_clients.py`): the original 1.6.4 client holds 1406
  stale cells off, 0 on.
- Lithium's `minimal_nonvanilla.*` and `world.explosions.block_raycast.skip_air`: Lithium documents each of these as
  a deviation from vanilla.
- KryptonReno's `serverEntityMoveOpt` (drops zero-velocity packets), `particlePacketOpt` and server-side entity and
  particle culling: each one sends different packets.

**Not in the core, but planned as a customizable extension (user 2026-10-19):** every behaviour-changing optimisation in this
section and the list below becomes a server extension (a mod on the item-3 mod system, one toggle per feature in the server
config / launcher, all OFF by default so a default server stays vanilla). Row SPX in docs/QUEUE.md; it starts when the mod
runtime (item 3 M2) exists. The items below were rejected only for the core:
- KryptonReno's compression level 4 and libdeflate: the bytes differ from Java's zlib at level 6, and our packet and
  region bytes are compared.
- Parallel or threaded lighting and entity ticks: they cannot keep the order of the single `World.random`, the entity
  ids and the light queue.
- Restructuring the ticking-chunk and spawn-chunk sets: they are `JavaHashMap`s whose tree bins break ties by
  identity hash, so their order is observable (D161).
- Precomputing the random-tick section mask: vanilla rereads each section during the loop, so a section created
  mid-loop is ticked.
- Lithium `alloc.nbt`: it changes the NBT key order, and the saved bytes depend on that order.

**Not applicable to 1.6.4:**
- Lithium's brains, POIs, sensors, voxel shapes, palettes, block states and game events.
- Phosphor's level propagator and pending-update bitsets: 1.6.4 has no lighting engine object, and its BFS runs
  inline.
- KryptonReno's VarInt and VarLong encoding (1.6.4 has neither), virtual threads (a Java feature), Happy Eyeballs (a
  client-side feature) and OreUI.

**Already done:** PERF 10.1 has the full table. Round 4 adopted Lithium's `explosions.block_raycast`,
`collections.*` and `alloc.*` and Krypton's CFB8 and zlib speed-ups (the same bytes). Rounds 2 and 7 covered
`world.tick_scheduler` and `chunk_access`.

## 4. The bench (before / after for every SP slice)

**Tool:** `crates/mc-server/examples/perf_probe` (PERF 1, 10.2, 12.1), built and run on Linux since SPB (the GCP VM; the
in-process `--profile` sampler stays Windows-only). Parsers and summary: `tools/scripts/perfbench.py` (`test_perfbench.py`).

**Command (SPB, the one to use):**
`python -I tools/scripts/remote.py perf --vm gcp --rev A --rev B --rounds 5`
- `--rev A` is before, `--rev B` after (one `--rev` or none benches the current work alone). Both sides run the probe
  source of the current work, so only the server code differs. Phases `crowd` (exploring) and `busy` (about 2600
  entities, steady state) by default; `--phases` for others, `--no-profile` for timings only.
- The job builds both, runs A B A B ... for the rounds, then one `perf record` (cpu-clock, 999 Hz) per side. The output
  table: per phase and side the rounds, ticks, entities, mean, median and p95 tick ms (medians over the rounds), the
  CPU seconds and the range of the means, then `gain B over A` (percent quicker) and the tick thread's top self
  symbols. The JSON (`summary`, `shares`, `loads`) is in `U:/mcwt/reports/perf-<name>-gcp.json`.
- The probe's encryption now uses `mc_net::cfb8` (as the server), so its `enc` share is not comparable with section 1.
- Measured SP1 (`31f2aac5` against its first parent `97e2a581`, GCP, 5 interleaved rounds, medians of the rounds; two
  runs): busy mean tick 16.80 to 15.77 ms (+6.2 %; run 1 +5.4 %), busy p95 26.19 to 25.58 ms (+2.3 %; run 1 +1.6 %);
  crowd mean 20.35 to 20.17 ms (+0.9 %; run 1 +1.5 %), crowd p95 +0.4 % (run 1 +0.1 %). In run 2 the per-round
  busy means do not overlap (A 16.78 to 16.86, B 15.67 to 16.07): busy is the signal, crowd is inside the noise.

**Run on Windows (with the sampler; the Linux command above has no `--profile`):**
`cargo run --release -p mc-server --features perf-probe,perf-layer --example perf_probe -- --out DIR --digest crowd busy tnt`
- The default world is seed 3 with `--crowd 8`.
- Add `--profile` for the shares.
- Run interleaved A B A B A B, three per side. Record the machine load before each run.
- Report the tick-thread CPU in seconds and the tick median / p90 / p99 per phase.
- The baseline is section 1: 6.35 / 17.78 / 7.37 s, one run on main 92ba73cd.

**Determinism gate:** `stress.py` with `MC_STRESS_ARGS="crowd busy tnt --crowd 8"` against main.
- The region files (NBT and raw sectors) and the per-tick digest must be **identical**. The digest covers every byte
  sent, `World.random`'s seed and the counts.
- For SP7: `check_multiplayer.py` plus the join tests.

**Suites:** `remote.py test --vm gcp` (the whole testpar, both profiles) and `remote.py clippy`, as for any slice.
`verify --perf-layer` before landing. The suites that must stay identical are named per slice below.

## 5. Order and what can start now

1. **SPB, SP1, SP2 and SP3 can start now, in parallel.** They touch disjoint files: `perf_probe/`, `tracker.rs`,
   `world.rs` + `chunk_lookup.rs`, and `ai.rs`.
2. **SP4 and SP5 come after SP3**, because all three touch the entity tick paths. SP4 is the riskiest core change (the
   old-state semantics) and gets an Opus review.
3. **SP6 after SP2**, which has the same `update_light` entry.
4. **SP8 any time.**
5. **SP7 after SPB**, so it can be measured on the VM.
6. The later rows need a probe phase first: `hopper` (a 64-hopper item sorter) and `wire` (a 15-wire clock field).

Expected total if the estimates hold: busy (steady state, 2600 entities) about 1.3x, tnt about 1.3x, crowd
(exploring) about 1.2x. The rest of crowd is population, which stays serial (PERF 4).

## 6. Briefs (porter template, `.claude/skills/slice/brief.md`; every brief starts with its header: porter.md,
worktree link, ff-only main)

### SP1: tracker without per-tick clones (Haiku)
**What exists.** `Net::send_data_and_attributes` (`mc-server/src/tracker.rs:1749`) runs every tick for every tracked
living entity. Each time it clones `living_of(e)` and the whole `Entity`, even when `tracked_attrs` is empty and no
speed or health flag is dirty. `current(e)` (`tracker.rs:248`) returns a new `Vec` per entity per tick, which
`tracker_tick` (`:1485`) feeds to `SyncedData::update`.
**Change.**
- Take the clones only on the path that builds entries, when `taken` is non-empty or the horse branch applies.
  Otherwise borrow.
- `current` writes into a buffer that `Net` owns and reuses (`current_into(e, &mut Vec)`).
- Keep the order of every update, `mark_dirty` and send.
**Proof.**
- The whole testpar on GCP, with these suites identical: `oracle_mpbasics`, `oracle_b4mp*`, `oracle_horses`,
  `oracle_horseinv`, `oracle_potions`, `oracle_effects`, `oracle_crowdsoak`, `oracle_mpsoak`.
- The probe digest identical (section 4) and the bench A/B.
**May not change:** packet order and contents, and any `World` state.
**Files you own:** `crates/mc-server/src/tracker.rs`.
**Done:** the template's checklist (mutants on `tracker.rs`).

### SP2: chunk-presence memo (Sonnet)
**What exists.**
- `World::is_area_loaded` (`world.rs:1599`) is called with range 17 by every `update_light` (4.7 % of crowd).
- `is_area_loaded_box` (`:1611`) is called by every entity tick (`entities.rs:675`, a +-32 box).
- Both ask `ChunkLookup` for up to 25 chunks. Its 64 direct-mapped slots miss when the callers jump between distant
  chunks, and a miss on an unloaded chunk is never cached.
**Change.**
- Add a `generation: u64` to `ChunkLookup`, bumped by `insert` and `remove`. Those are the only structural changes:
  the same invariant as its slots.
- `is_area_loaded*` keeps a small memo keyed by the chunk range (cx0, cz0, cx1, cz1) and the y check. A hit is valid
  only for the same generation.
- Keep the y-range early returns exactly as they are now.
- `checked` builds recompute every hit and assert that it is equal.
**Proof.**
- With the light, population and tick suites identical: `oracle_light`, `oracle_lightorigin`, `oracle_lightstream`,
  `light_dirty`, `oracle_ticks`, `oracle_population`, `oracle_long`, `oracle_soak`.
- Probe digest and region files identical; bench A/B (crowd, busy).
**Files you own:** `crates/mc-core/src/world.rs` (those two functions) and `world/chunk_lookup.rs`.

### SP3: path finding through a ChunkCache window (Sonnet)
**What exists.** `World::find_path` (`world/ai.rs:395`) first loads the chunks of its window (vanilla's `ChunkCache`
constructor). Then `build_path`, `neighbors` (`:490`, which returns a fresh `Vec`), `valid_node` (`:340`) and
`blocking_type` (`:282`) read every cell through `World::get_block` / `get_block_metadata` (the hash map, then the slot
cache). This is 13 % of busy and 19 % of tnt.
**Change.**
- After the loading loop, build a window of `*const Chunk` per (cx, cz), as `ChunkCache.chunkArray` does.
- The search reads blocks through it: section, then `Section::get_block`, with exactly the values `get_block` returns
  today (y outside 0..256, a missing section).
- A cell outside the window falls back to the present `World` call, unchanged, including any load it triggers.
- No world mutation may happen while the window lives. `debug_assert` it with the `ChunkLookup` generation from
  SP2, or a local check.
- `neighbors` fills a `[usize; 4]` plus a count instead of a `Vec`.
**Proof.**
- Mob suites identical: `mob_run`, `oracle_breed`, `oracle_biomeai`, `oracle_poolmobs`, `oracle_golems`,
  `oracle_ocelot`, `oracle_pigmen`, `oracle_leader`, `oracle_doors`, `oracle_skeleton`, `oracle_creepermobs`,
  `oracle_b4zoo*`, `oracle_nightspawn`.
- Probe digest identical; bench A/B (busy, tnt).
- A unit test: random searches in a generated world, comparing the path with the window and without it.
**Files you own:** `crates/mc-core/src/world/ai.rs`.

## Worldgen noise and LOD (user question 2026-10-19: FastNoise, Noisium, voxy-style LODs)
- 1.6.4 terrain comes from `ChunkProviderGenerate` with `NoiseGeneratorOctaves` (improved Perlin, doubles). The core must give
  the same terrain bit for bit, so a different noise algorithm (FastNoise's own noise types) cannot replace it in the core.
- What can come in: the techniques (Noisium-style caching of samples the generator computes twice, skipping recomputation
  of the same octave inputs, vectorised loops that do exactly the same double operations in the same order: no FMA, no
  reassociation). Each must keep the terrain goldens (`terrain.golden`, world suites) identical.
- For LOD (voxy-style: LOD built from real chunks, far terrain pre-generated): the gain is in generation throughput and
  in generating on worker threads. Generation of a chunk itself is order-independent only up to population (population reads
  `World.random`), so threaded terrain noise is possible in the core, threaded population is not (extension only).
- Slice SP9 (research first, then port): measure the generator's share (exploring phase), port exact-result caching / SIMD,
  and design the off-thread terrain-noise pass that LOD pre-generation will use. A non-vanilla fast-noise generator for LOD
  only (distant terrain that is never played) would be an extension.

