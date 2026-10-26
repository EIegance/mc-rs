# SERVER_PERF.md - Lithium, Phosphor and Krypton on the Rust server (plan SP0, 2026-10-19)

The user asked (2026-10-19) to port the parts of three server performance mods that fit our Rust server, in the code
and not as an extension: Lithium (CaffeineMC/lithium), Phosphor (CaffeineMC/phosphor-fabric) and KryptonReno
(404Setup/KryptonReno). Hard rule 1 limits what can go in. Every oracle golden must stay identical: packets, entity
states, `World.random` draws, saved files. A technique goes into the core only if it computes the same values in the
same order. Anything that changes behaviour goes to a mod: the server light mod (QUEUE row SL) or the mod system
(`docs/decisions/pending/item3-mod-system.md`). The research notes are in `docs/decisions/pending/sp0-research.md`.
`docs/PERF.md` holds the earlier rounds. Round 4 (PERF 10) already studied Lithium and the original Krypton and
adopted the parity-safe parts. This plan covers what is left, ordered by a fresh measurement.

## 0. Re-profile 2026-10-21 (after SP1, SP2, SP4, SP5, SP10 landed; SP3, SP6, SP8 measured as noise)

**This section replaces the ranking of sections 1 and 2 where they disagree.** Sections 1 and 2 were measured on 92ba73cd
(before any SP slice landed); the shares and estimates there are history.

### 0.1 Status of the earlier slices

| id | status |
|---|---|
| SPB | landed 1348447b (`remote.py perf`). 2026-10-21: `--callgraph` (frame pointers + `perf record -g`: inclusive shares, collapsed stacks), and `perfbench.py` no longer fails on untimed phases (`gen`, `save`: they are skipped in the medians) |
| SP1, SP2, SP4, SP5, SP10 | landed (+6..8 % each on their scenario) |
| SP3 | DROPPED (8 quiet rounds +0.3 % / -0.2 %). **Re-judge:** the probe's `busy` has path finding at 7.4 % only; under a real bot soak at night it is 28 % (12 bots) and 14 % (32 bots). The window idea was not the lever; SP12 below is (a per-search memo, because every cell is evaluated about 4 times) |
| SP6 | measured, no gain after SP10 (`sp6-light-fast-paths-not-landed.md`): the light functions are ~2 % of crowd / busy / tnt; 12 % only in the artificial `edit` phase. The probe's `edit` phase is kept |
| SP7 | NOT STARTED (no QUEUE row, no commit). Measured now: the socket layer is 3.8 % of the tick thread at 12 bots and 6.0 % at 32 (CFB8 3.3 %, write syscall 0.8 %, read 1.0 %): about 0.19 % per connected player, so ~19 % at 100 players. Still right, but 6th, not 1st (see 0.5) |
| SP8 | measured, no gain (`sp8-vein-dz-table.md`, crowd -0.7 % / busy +0.1 %); the cost of `VeinFeature::place` is the per-cell `get_block` / `set_block_with_metadata` |
| SP9 | not started (worldgen noise): population, not noise, is the exploring cost (0.3: `populate_chunk` 40 % of `fly`) |
| "compression off-thread, identical bytes" | ALREADY DONE (PERF 2/6/12, `deferred.rs`): Packet51/56 are deflated by 8 `chunk-zlib-N` workers and written into their reserved stream places at the end of the tick; region chunks by the `File IO Thread`. Measured: `resolve_deferred` is 0.6 % of the tick thread (it never waits), `chunks_packet_parts` (the chunk bytes, which must be read on the tick thread) 1.2 %. Together the workers and the IO thread use 21-29 % of the server's CPU, off the tick thread. Nothing left to win there |
| "chunk sending batching" | Packet56 (5 chunks a tick per player, vanilla's `chunkBatch`) is the batching; nothing in it can change without changing packets |

### 0.2 Method (reproducible)

- Machine: aws (16 vCPU, shared with other agents' jobs: absolute ms are indicative, the shares are not affected). Release +
  `perf-layer` + `-C force-frame-pointers=yes` (same code otherwise), `perf record -F 999 -e cpu-clock -g`, tick thread only.
  `debug = 1` is on in release. **Frame pointers skip leaf functions, so `callers X` of a leaf (`Section::get_block`, `ChunkLookup::fill`)
  names the caller's caller; read callers of non-leaf functions only.**
- Probe scenarios (in-process, 1 round, `remote.py perf --vm aws --rounds 1 --callgraph --phases fly crowd busy tnt` and `--phases edit`):
  `fly` (1 creative flyer, exploring, 401 ticks), `crowd` (8 flyers), `busy` (night, mobs on, 16 clocks, 1200 ticks, 2910 entities),
  `tnt` (9x9x9 cube, after `busy`: 3621 entities), `edit` (8 block edits a tick, alone). The probe's CFB8 copy runs on the tick thread.
- Realistic load (`python -I tools/scripts/perf_serve.py vm --vm aws --bots 12|32`): the real `mc_serve` (loopback sockets, CFB8,
  Packet56 workers, IO thread) with `mc_bot --portal --churn` bots (the PT1 soak setup: walking, building, fighting, chatting, dying,
  nether portals; night, `doDaylightCycle false`), 75-90 s warm-up, then 200 s of `perf record -g -p <pid>` over all threads.
- Query the stacks: `python -I tools/scripts/perf_stacks.py incl|callees|callers|self FILE SYMBOL` (files: `U:/mcwt/reports/perf-*-stacks/`,
  `perfserve-*/stacks-tick.txt`).

| scenario | ticks | entities | tick mean / p95 ms | tick-thread cpu |
|---|---|---|---|---|
| fly | 401 | 336 | 9.6 / 28.1 | 3.84 s |
| crowd (8) | 401 | 1679 | 21.0 / 48.6 | 8.50 s |
| busy | 1200 | 2910 | 22.6 / 32.6 | 27.18 s |
| tnt | 300 | 3621 | 27.7 / 46.3 | 8.30 s |
| edit | 400 | 147 | 2.3 / 6.0 | 0.93 s |
| soak 12 bots | 200 s | ~170 known per bot | 7-17 / 17-27 (`MC_TICKSTAT`) | 55.6 s = 28 % of a core (79 % of the server's 70 cpu-s) |
| soak 32 bots | 200 s | | 17-31 / 25-40, one 526 ms tick at the start | 84.6 s = 42 % of a core (71 % of 119 cpu-s) |

### 0.3 Top 10 hotspots per scenario (inclusive share of the tick thread; wrappers like `tick_entities` left out; nested items marked `>`)

Proposal ids are in 0.4. "none" = vanilla work or no identical shortcut known.

**busy** (22.6 ms): 1. `tick_server` 19.1 (random-tick loop self 5.9; ticking-set rebuild `JavaHashMap<_,ChunkPos>::insert` ~4; `tick_block` 3.6) -> SP18, SP14 |
2. tracker `entity_map_tick` 17.1 (> `SyncedData::update` 7.8, whose `JavaHashMap<SyncedEntry,i32>::get_mut` is 7.3 self; `current_into` 2.2) -> **SP11** |
3. `entity_working_copy` 14.0 (> `PathMob::clone_from` 12.1: `LivingBase` 5.9 of which `ModList` 3.8, `GoalSelector` 2.3, `Navigation` 0.7) -> **SP13** |
4. `animal_server_tick_ai` 13.3 (> `goal_selector_tick` 8.4, `find_path` 7.4, `target_goal_can_start` 4.0) -> **SP12** |
5. `entities_in_box_of` 8.3 (7.9 self; callers target selectors 3.7, vehicle collisions 2.9, cramming 1.3) -> SP17 |
6. `living_move_by` / `move_collide` 6.5 / 6.0 (> `get_collisions_for` 5.7, `block_collisions_list` 2.9) -> SP15 |
7. `living_base_tick` 5.2 (> `check_water_collisions` 4.2 > `apply_liquid_drag` 4.9 self: a 2-3 x 2-3 x 2-3 block scan per living entity per tick, almost always air) -> **SP15** |
8. `ChunkLookup::fill` 5.2 self + `area_loaded` 4.1 (the 5 x 5 chunk check per entity; the 16 x 16 slot window misses in a world of ~3 800 loaded chunks) -> **SP14** |
9. `Section::get_block` 4.1 self (the cells of 6/7/8) -> SP15 | 10. `tick_block` 3.6 (> `leaves_tick` 1.9) -> none.

**tnt** (27.7 ms, 3621 entities after `busy`): 1. `entity_map_tick` 19.7 (`SyncedData::update` 8.6) -> SP11 | 2. `tick_server` 14.2 -> SP18 |
3. `entity_working_copy` 13.5 -> SP13 | 4. `entities_in_box_of` 8.6 -> SP17 | 5. `animal_server_tick_ai` 7.8 -> SP12 |
6. `move_collide` 6.6 (> `get_collisions_as` 6.1) -> SP15, SP17 | 7. `apply_liquid_drag` 6.3 -> SP15 |
8. `tnt_tick` 5.7 (> `explode_full_body` 5.5) -> none (PERF 10 did the rays) | 9. `fill` 5.4 + `area_loaded` 4.4 -> SP14 | 10. `item_tick` 3.8 -> later (item merge by kind).

**soak, 12 bots** (night, bots hunted by mobs): 1. `animal_server_tick_ai` 32.4 = `goal_selector_tick` 30.0 = `find_path` 29.4 (> `valid_node` 19.5, `blocking_type` 13.3 with 12.6 self,
`Search::node` 7.4, `shift_down` 3.2, `finish_grow`/realloc 2.7) -> **SP12** | 2. `tick_server` 19.1 (`check_border_light` 2.3, ticking set ~3.2) -> SP18 |
3. `entity_map_tick` 8.5 (> `SyncedData::update` 3.8) -> SP11 | 4. `entity_working_copy` 7.0 -> SP13 | 5. `handler_tick` 6.2 (`player_manager_move` 2.7, `server_tick_player` 2.8 with `change_dimension` 1.8) -> none |
6. `load_chunk` 5.7 (populate 3.1, generate 1.3, region read 0.6) -> none | 7. `entities_in_box_of` 3.9 -> SP17 | 8. `poll_at` 3.8 (> `write_out_net` 2.4 of which CFB8 1.7, read 0.7) -> SP7 |
9. `update_light` 3.5 -> none (SP6) | 10. `living_move_by` 3.3, `fill` 2.7 + `area_loaded` 1.7 -> SP15, SP14.

**soak, 32 bots**: 1. `tick_server` 20.5 (ticking-set rebuild ~4.7: `insert` 2.7 + 2.1, `TreeBin::find_from` 2.8 inside; `tick_block` 3.0; `check_border_light` 1.7) -> SP18 |
2. `animal_server_tick_ai` 17.4 (`find_path` 13.8) -> SP12 | 3. `entity_map_tick` 11.1 (`update` 5.3) -> SP11 | 4. `entity_working_copy` 8.7 (`ModList` 2.5) -> SP13 |
5. `handler_tick` 7.0 | 6. `poll_at` 6.0 (CFB8 3.3, read 1.0, write 0.8) -> SP7 | 7. `entities_in_box_of` 4.8 -> SP17 | 8. `living_travel_inner` 4.2 (`apply_liquid_drag` 2.6) -> SP15 |
9. `load_chunk` 3.7 | 10. `fill` 3.4 + `area_loaded` 2.1 -> SP14.

**fly** (exploring, 1 player): 1. `populate_chunk` 40.1 (> `biome_decorate` 31.2: `place_veins` 19.4 / `VeinFeature::place` 12.6 self, `LiquidFallFeature` 8.4; structures 1.4) -> SP19 |
2. `set_block_with_metadata` 21.5 (shared with 1; `update_light` 9.3) -> none | 3. `unload_chunk_now` 16.9 (chunk NBT tree: `write_nbt` 7.1 with `JavaHashMap<Nbt>::insert` 4.1 and `JString::from` 2.3; region encode 4.0 + tree drop 2.3 are the probe's inline IO, the server queues them to the IO thread) -> SP16 |
4. `tick_block` 12.7 (> `liquid_spread_to` 9.6 > `liquid_distance_to_gap` 7.6, `liquid_blocking` 4.3: fresh liquids tick at once) -> SP19 | 5. `update_light` 9.3 / `chunk_light_gaps` 5.6 -> none (SP6) |
6. `StructureFeature::place_in_chunk` 6.8 (`save_structure` 5.4: the snapshot `to_nbt` of the mineshaft pieces) -> none (snapshot semantics, see 0.6) | 7. allocator `realloc`/`finish_grow` 5.7 (NBT building) -> SP16 |
8. CFB8 3.0 (probe copy) -> SP7 | 9. `entity_map_tick` 3.7 | 10. `chunk_map_tick` 2.3.

**crowd** (8 flyers): 1. `handler_tick` 33.9 -> `player_manager_move` 32.7 -> `load_chunk` 30.7 -> `populate_chunk` 27.0 (> `place_veins` 14.7) -> SP19 | 2. `tick_server` 22.7 (`tick_block` 10.9, `liquid_spread_to` 6.2) -> SP19 |
3. `tick_entities` 24.4 | 4. `entity_map_tick` 7.8 (`update` 3.3) -> SP11 | 5. `update_light` 6.5 | 6. CFB8 5.1 (probe copy, 26 MB) -> SP7 | 7. `entity_working_copy` 5.1 -> SP13 |
8. `player_server_tick` 5.0 (> `chunks_packet_parts` 2.0) | 9. `finish_grow`/realloc 3.8 | 10. `fill` 3.3 + `area_loaded` 2.5 -> SP14.

**edit** (8 edits a tick, 2.3 ms): `tick_server` 44.8 (`tick_block` 18.0, `leaves_tick` 10.7, `do_scheduled_ticks` 11.7), `update_light` 16.6, `chunk_light_gaps` 9.1, `falling_block_tick` 6.1,
`pending_ticks::pop_first` 4.3, CFB8 4.2. Nothing above 2 ms: not a target.

### 0.4 Proposals (all behaviour-identical; the gain column is the expected realised gain: about 0.6 of the share removed, because the SP3 / SP6 / SP8 estimates were not realised)

| id | idea (source) | removes | expected gain | risk | size / model |
|---|---|---|---|---|---|
| **SP11** | `SyncedData` direct slots: `entries` stays a `JavaHashMap` only for the iteration order; reads / writes go through a `[u8; 32]` id -> position table into a `Vec<SyncedEntry>`, the order list is rebuilt on `register` / `add` only. `collect_dirty` stops calling `key_list()` (a `Vec` per entity per tick). Tracker: one `entity_map` lookup per entity instead of three (Lithium `alloc.entity_tracker`, Krypton `trackedEntityOpt`) | `get_mut` 7.3 self (busy), 8.0 (tnt), 3.5 / 5.0 (soak 12 / 32), `key_list` allocs | busy +5, tnt +6, soak12 +2.5, soak32 +3.5, crowd +2 | very low: same values, same order; `checked` asserts the order list against the map | S, Haiku |
| **SP12** | Path search memo + arena: (a) `blocking_type` memoised per search in a dense window array keyed by the cell (the search reads the same cell as a neighbour of up to 4 nodes and in the step-down loop; the world, `bounds` and the flags are fixed during a search; the rail case that reads the entity's own cell is constant too); (b) `Search` buffers (`nodes`, `by_hash`, `heap`) reused from a `World` pool instead of allocated per call; (c) `neighbors` returns `[usize; 4]` + count. (Lithium `ai.pathing`; revives SP3's goal with the lever the profile shows) | `blocking_type` 12.6 self -> ~4, `Search::node` / `finish_grow` / hashing ~6 -> ~2 (soak 12) | soak12 +10..12, soak32 +5, busy +2.5 | low-medium: a memo hit must equal the evaluation; `debug_assert` re-evaluates every hit; `is_in_lava(e)` / `door_combined_metadata` / pool counters (`vec3_pool.create_n`) must be touched exactly as today (memoise only the pure part, replay the draws) | M, Sonnet, Opus reads the pool-counter argument |
| **SP13** | Cheaper entity working copy: `AttrMod.name` as `Arc<str>` (34 construction sites) so `ModList::clone_from` copies 24-byte values; `Goal` state kept as is, but `GoalSelector::clone_from` skips goals whose bytes are equal when the variant is a unit/Copy-like one, equipment `[Option<ItemStack>; 5]` `clone_from` through `Option::clone_from` per slot; measure what is left, then decide on a "read view" split | `ModList` 3.8 + `GoalSelector` 2.3 + equipment 0.7 (busy) | busy +4, tnt +4, soak12 +2.5, soak32 +3 | low (equal values) | M, Sonnet (Opus review of any `Arc` effect on `Send`: the integrated server thread) |
| **SP14** | Chunk lookup that stops missing: slot window 16 x 16 -> 64 x 64 (~3 800 loaded chunks in `busy`; 96 KB, the slots are `Cell`s already), and the area memo's hash (`cx0*31 ^ cz0*17 ^ cx1*7 ^ cz1` collides by construction for the ranges of neighbouring entities: use a multiplicative mix of all four) plus 2048 cells | `fill` 5.2 self, `area_loaded` 4.1 (busy); 5.4 / 4.4 (tnt) | busy +4, tnt +5, soak +2.5 | very low (a cache; `debug_assert` against the map) | S, Haiku |
| **SP15** | Box reads by section: `apply_liquid_drag` / `contains_material` / `block_collisions_list` read their box column by column through one section pointer (a `BlockBox` reader), and `Section` keeps a `liquid_count` next to `non_air` (`checked` recounts) so a box inside sections without water or lava skips the scan (Lithium `entity.collisions.*`, `block.fluid`) | `apply_liquid_drag` 4.9 self, `block_collisions_list` 2.9, `Section::get_block` 4.1 (busy) | busy +4, tnt +5, soak +2 | low-medium: every writer of `Section.blocks` (pub field) must go through the counter: grep first, `checked` recount at chunk load / save | M, Sonnet |
| SP7 | (unchanged) per-connection CFB8 + write on a writer thread | `poll_at` 3.8 / 6.0 (12 / 32 bots), 19 % at 100 players | soak32 +4, 100 players +12 | low | M, Sonnet |
| SP17 | `entities_in_box_of`: per-section-list class counts (skip a list with no entry of the mask without touching it); no cached boxes (they go stale unless every mover updates them) | `entities_in_box_of` 7.9 self busy | busy +2 (the vehicle-mask queries, 2.9 of the 7.9) | low | S-M, Sonnet |
| SP18 | Ticking-chunk set rebuilt only when the players' chunks changed: replay `identities.next()` the same number of times, and keep the old set only if no two keys share a `hashCode` (identity breaks ties only among equal hash codes; D161 says the order is observable, the guard keeps it) | rebuild ~3.2 (soak 12), ~4.7 (soak 32), ~4 (busy) | soak32 +3, busy +2.5 | medium: Opus design and proof (the table's capacity history, tree bins) | M, Opus + Sonnet |
| SP16 | Chunk NBT without allocation churn (`write_nbt` builds a `JavaHashMap<Nbt>` of `JString` keys per chunk): key `JString`s interned / static, `JavaHashMap` presized to the final size (the table size is observable: it must reach the same capacity as the incremental growth does) | ~7 % of `fly`, 0.3 % of soak | exploring +5 | medium (the saved bytes depend on the key order) | M, Sonnet |
| SP19 | Population: liquids and veins through a block cursor (one chunk resolve per column) | `place_veins` 19, liquid 8 (fly) | exploring +5 | medium-high: SP8 showed the per-cell math is not the cost, and `set_block` may load a chunk inside the loop | M, Sonnet, low confidence |

### 0.5 Next slices (order)

1. **SP11** (S, Haiku): the cheapest, widest (+2..6 % in every scenario).
2. **SP12** (M, Sonnet): the largest single item in a real night server (path finding is 28 % at 12 bots).
3. **SP13** (M, Sonnet): +3..4 % everywhere there are mobs.
4. **SP14** (S, Haiku): +2.5..5 %, tiny diff, zero behaviour risk.
5. **SP15** (M, Sonnet): +2..5 % where mobs live in or near water, and the base for the other box readers.
Then SP7 once 30+ players are a target, SP18 with an Opus design. Together (SP11-SP15) about +15 % busy, +16 % tnt and +15 % on a night soak with 12 bots
(the sum of the gain column x 0.75 for overlap: busy 5 + 2.5 + 4 + 4 + 4 = 19.5; tnt 21.5; soak 12 20.5).

### 0.6 Rejected or not safe, with the evidence

- Deferring `StructureFeature::save_structure`'s `to_nbt` (5.4 % of `fly`): the pieces' state at the call is what vanilla writes (a mineshaft piece changes after `place`: spawner / rails flags), so the NBT is a snapshot; a lazy build would write the later state.
- Threading population: it reads and writes neighbours and its order is the chunk order (PERF 4).
- `Entity` double buffering / tick in place (the 14 % clone): other entities read `entity_map[id]` (old state) during the tick; only a full audit of the readers could drop the clone. SP13 shrinks the copy first.
- A cross-tick cache of failed path searches (zombies behind walls repeat the same search every few ticks): equal results need a block-change stamp per chunk in range and the chunk loads the search triggers replayed; do SP12 first and re-measure.

### 0.7 Briefs for the next five (porter template; every brief starts with its header: porter.md, worktree link, ff-only main; bench with `remote.py perf --vm aws --rev A --rev B --rounds 5 --phases busy tnt crowd` and, for SP12, the soak: `perf_serve.py vm --bots 12` before / after)

**SP11: SyncedData direct slots (Haiku).**
- *What exists.* `SyncedData` (`crates/mc-net/src/packets.rs`, ~l. 243) keeps its entries in a `JavaHashMap<SyncedEntry, i32>` because the
  iteration order of Java's `HashMap<Integer, Entry>` is the serialization order. `update`, `set_silent`, `mark_dirty`, `value` each probe
  that map; the tracker (`tracker.rs` `tracker_tick`, `current_into`) calls `update` about 10 times per entity per tick. `collect_dirty`
  calls `key_list()` (a `Vec`) per call.
- *Change.* Add `slot: [u8; 32]` (id -> index, 0xFF absent) and `vals: Vec<SyncedEntry>` (registration order); `order: Vec<u8>` (ids in the
  `JavaHashMap`'s iteration order) is recomputed from the map in `register` / `add` only (rare), and `collect_dirty` / `get_all` / `serialize`
  walk `order`. Keep the `JavaHashMap` as the order oracle (a key-only one is enough). `add` on an existing id replaces the entry in place.
  Ids above 31 stay the `IllegalArgumentException` path. In `tracker_tick`, take the entity once instead of three `get_mut`s.
- *Proof.* A unit test with random register / add / update / set_silent / mark_dirty / collect_dirty / get_all against a copy of the old
  implementation (kept in the test), ids 0..40; then `oracle_mpbasics`, `oracle_b4mp*`, `oracle_horses`, `oracle_horseinv`, `oracle_potions`,
  `oracle_effects`, `oracle_crowdsoak`, `oracle_mpsoak`, the probe digest (section 4). Bench: busy / tnt.
- *May not change:* the order of entries in any packet, the dirty flags. *Files:* `crates/mc-net/src/packets.rs`, `crates/mc-server/src/tracker.rs`.

**SP12: path search memo and arena (Sonnet, Opus reads the proof).**
- *What exists.* `World::find_path` (`world/ai.rs` ~l. 454) builds a `Search` with fresh `Vec`s and a `PosMap` per call; `neighbors` returns a `Vec`;
  `valid_node` / `blocking_type` re-read the same cells: each cell is a neighbour of up to four nodes, and `valid_node` re-checks `y + up` and the
  step-down cells. `blocking_type` is 12.6 % self of a 12-bot night soak, `Search::node` + `finish_grow` another ~9 %.
- *Change.* (a) A dense memo of `blocking_type(x, y, z)` inside the search: a `Vec<i8>` for the window the search can touch
  (`start +- (range + 16)` in x / z, y 0..256 in 16-high bands allocated on demand), filled lazily, cleared by a generation counter, owned by a
  pooled `Search`. The result of `blocking_type` depends only on (x, y, z), `bounds`, the three flags, the world (constant during a search) and
  the entity's own cell for rails (constant): memoise it per search only. The `vec3_pool` / `is_in_lava` side effects must run exactly as today:
  read `blocking_type` and its callees first and memoise only the branches without any (return the memo only when the evaluation took no pool draw;
  count them with a debug counter). (b) Keep one `Search` in `World` (taken out and put back around `find_path`; `Vec::clear`, `PosMap::clear`).
  (c) `neighbors` fills `[usize; 4]` and a count.
- *Proof.* A unit test over random generated worlds (open ground, walls, doors, water, lava, rails, fences): for random start / target pairs the
  path, `closest`, the number of nodes and the `vec3_pool` counter after the call are equal with and without the memo (the old path kept in the
  test, behind `#[cfg(test)]`). Mob suites: `mob_run`, `oracle_breed`, `oracle_biomeai`, `oracle_poolmobs`, `oracle_golems`, `oracle_ocelot`,
  `oracle_pigmen`, `oracle_leader`, `oracle_doors`, `oracle_skeleton`, `oracle_creepermobs`, `oracle_b4zoo*`, `oracle_nightspawn`; probe digest.
  Bench: the 12-bot soak (before / after the tick thread's `find_path` share and cpu-s) and busy.
- *May not change:* any path, any draw, the chunks `find_path` loads. *Files:* `crates/mc-core/src/world/ai.rs` (+ the `World` field).

**SP13: cheaper entity working copy (Sonnet).**
- *What exists.* `entity_working_copy` is 14 % of busy: `PathMob::clone_from` copies `LivingBase` (5.9: `ModList` 3.8 because every `AttrMod` owns a
  `JString` name, its `clone_from` allocates or copies), `GoalSelector` (2.3: `Vec<(i32, Goal)>`, `Goal` is a 100+ byte enum cloned variant by
  variant), the equipment slots (0.7) and `Navigation` (0.7).
- *Change.* `AttrMod.name: Arc<JString>` (34 construction sites; `Arc::clone` is one atomic add; no mutation of a name exists: check with grep).
  `GoalSelector::clone_from`: copy element by element with `clone_from` so a `Goal` variant that is plain data copies by `memcpy` of its fields;
  look at the asm / a micro bench of `Goal::clone_from` before deciding whether a manual `Copy`-like fast path for the 25 variants without
  `Path` / `Vec` pays. Then re-profile; only if `PathMob::clone_from` is still above 6 % write down the "read view" audit (who reads
  `entity_map[id]` during `id`'s own tick) as the next slice, do not start it.
- *Proof.* The whole testpar (every entity suite; `crates/mc-core/tests/entity_clone_from.rs` is the existing clone-equality test), probe digest identical, bench busy / tnt. `Entity` stays `Send` (check the integrated server).
- *May not change:* any field value after the copy. *Files:* `crates/mc-core/src/entity.rs` (+ the construction sites the compiler lists).

**SP14: chunk lookup that stops missing (Haiku).**
- *What exists.* `ChunkLookup` (`world/chunk_lookup.rs`): `SLOTS = 256` direct-mapped on `(cx & 15, cz & 15)`; in a world of ~3 800 loaded chunks two
  chunks 16 apart evict each other, so `fill` (a `HashMap` probe) is 5.2 % self in busy. `area_loaded` memoises by `h = cx0*31 ^ cz0*17 ^ cx1*7 ^ cz1`
  in 512 cells: ranges of neighbouring entities collide by construction, so `tick_entity_with`'s 5 x 5 check keeps rescanning (4.1 %).
- *Change.* `SLOTS = 4096` indexed `((cx & 63) << 6) | (cz & 63)` (keep `slot()` the one place), a multiplicative mix of the four range values for the
  area memo, `AREA_ENTRIES = 2048`. Nothing else: the invalidation (generation, `clear`) stays.
- *Proof.* The module's own random-sequence test with keys that collide in both windows, `crates/mc-core/tests/area_loaded_memo.rs`; `oracle_light`, `oracle_population`, `oracle_ticks`,
  `oracle_long`, `oracle_soak`; digest. Bench busy / tnt; check the 96 KB does not hurt `fly` / `crowd` (L1 misses on the first touch).
- *Files:* `crates/mc-core/src/world/chunk_lookup.rs` only.

**SP15: box reads by section, liquid count (Sonnet).**
- *What exists.* `apply_liquid_drag` (`world/items.rs` ~l. 189, via `check_water_collisions` for every living entity every tick) calls `get_block`
  for each cell of the entity's box (2-3 per axis) and `block::by_id` for non-air; 4.9 % self in busy, 6.3 % in tnt. `block_collisions_list`
  (2.9 %) and `contains_material` read boxes the same way.
- *Change.* A `World::read_box(x0..x1, y0..y1, z0..z1, f)` that resolves the chunk once per column and the section once per 16 y, handing ids to `f`
  (same order x, y, z as the loops now: the callers draw nothing between reads). `Section` gets `liquid_count` (water 8, 9 and lava 10, 11) maintained
  next to `non_air`; `apply_liquid_drag` for water / lava returns early when every section the box touches has `liquid_count == 0` (it must still do the
  `is_area_loaded_box` test and the `vec3_pool.create_n(1)` it does first). Every writer of `Section.blocks` (it is `pub`: grep the workspace;
  chunk load, NBT read, `set_block`, population bulk writes) must go through the counter; `checked` builds recount the section on every call
  that returns early and assert.
- *Proof.* `oracle_b4qwater`, `oracle_liquidmix`, `oracle_boat*`, `oracle_squid*`, `oracle_slimewater`, `oracle_netherwater`, `oracle_throwwater`, `oracle_dragonwater`, the mob suites of SP12, `oracle_population`, `oracle_world`, `oracle_blocks`;
  a unit test that mutates sections through every public writer and compares `liquid_count` with a recount. Bench busy / tnt.
- *Files:* `crates/mc-core/src/chunk.rs`, `world/items.rs`, `world/entities.rs` (the readers).

---

## 1. (history, 2026-10-19) Measured: where the server spent its tick before the SP slices (main 92ba73cd, release + `perf-layer`, as the players' builds)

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
| SP1 (LANDED) | Tracker without per-tick clones and allocations; `current` into a reused buffer (Krypton `trackedEntityOpt` / `alloc.entity_tracker`, Lithium `alloc.entity_tracker`) | `tracker.rs` `send_data_and_attributes`, `current`, `tracker_tick` | busy/tnt ~4-6 % (of 13.9 %) | yes: the same values are read, only borrowed. Every packet suite + the probe digest | S | Haiku |
| SP2 (LANDED) | Chunk-presence memo: `is_area_loaded*` answers from a memo keyed by the chunk range and a chunk-set generation counter (Phosphor's two-entry chunk cache; Lithium `util.chunk_access`) | `world.rs:1599/1611`, `chunk_lookup.rs` insert/remove | crowd ~4 % (`update_light`'s 17-radius check), busy ~2 % | yes: a pure function of the loaded set, invalidated on every insert / remove. `checked` asserts each memo hit | S | Sonnet |
| SP3 (DROPPED, no gain on the probe; path finding is 28 % of a night soak: see 0.1, SP12) | Path finding through a ChunkCache window: a section-pointer array for the search box, as vanilla's `ChunkCache.chunkArray`; no `Vec` per `neighbors` call (Lithium `ai.pathing`) | `ai.rs` `find_path`, `blocking_type`, `valid_node`, `neighbors` | busy ~5 %, tnt ~7 % (of 13-19 %) | yes: the world does not change during a search, and reads outside the window keep the present path. Mob suites + digest | M | Sonnet |
| SP4 (LANDED) | Entity tick without fresh allocations: the working copy is `clone_from`'d into a reused scratch entity, and the old map copy becomes the next scratch (Lithium `alloc.*`, `collections.entity_ticking`) | `entities.rs:679`, the `Clone` impls of `Entity` / `PathMob` / `Living` (hand-written `clone_from` that reuses `Vec` capacity) | busy ~5-7 %, tnt ~5 % (of the 9.9 % clone + allocator) | yes: equal values; the old-state semantics stay (others still read the map copy). Full suite + digest | M | Sonnet, Opus review |
| SP5 (LANDED) | Entity queries: one map lookup per candidate in `entities_in_box`, and per-section class groups (players; vehicles: boats and minecarts) kept as ordered subsequences of the section lists, for target selectors and vehicle collisions (Lithium `chunk.entity_class_groups`, `entity.fast_retrieval`, `collections.entity_filtering`) | `explosion.rs:520`, `entity_sections`, `get_collisions_as`, `target_goal_can_start` | busy ~4-6 %, tnt ~5 % | yes, if each group is the same subsequence in the same order. Unit test against a scan of the full list; target and collision suites | M | Sonnet |
| SP6 (MEASURED, NO GAIN after SP10, not landed: 0.1) | Light fast paths (Phosphor `MixinChunkSkyLightProvider.propagateLevel` and `BlockStateLightInfo`): the six neighbour reads of `find_light` / the BFS from one section when the cell is inside it (local x/y/z in 1..14); opacity and emission from a flat `[u8; 4096]` table | `world.rs` `find_light`, `update_light`, `get_light`; `block_table` | crowd ~4-6 % (of 16.5 %) | yes: the same reads and the same queue (32768 cap, `< 17` cut-off) untouched. `oracle_light`, light fuzz vs the scalar path | S-M | Sonnet |
| SP7 (NOT STARTED; measured 3.8 % / 6.0 % of the tick thread at 12 / 32 bots: 0.1, 0.4) | Per-connection CFB8 + socket write on a writer thread (Krypton / Velocity natives: crypto off the game thread; `packetProcessorOpt`) | `netio.rs` `write_out` / `flush` / `flush_player` | crowd ~7 % (26 MB to 8 players), grows with players | the bytes per connection are unchanged and stay in order (one FIFO each). Only the time a write leaves changes, and no oracle test sees it. `check_multiplayer.py`, join tests, `integrated_loopback`. Ships in `perf-layer` | M | Sonnet |
| SP8 (MEASURED, NO GAIN, not landed: 0.1) | Ore veins: the `dz`-term table per step (one division per z, not per (x,y,z)) and the section pointer per column | `feature.rs:57-80` | crowd ~3-5 % (of 21.5 %) | yes: the same IEEE ops per value, computed once. `oracle_population`, `oracle_features`, `worlddefault` | S | Haiku |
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

**Call graph (2026-10-21):** `python -I tools/scripts/remote.py perf --vm aws --rounds 1 --callgraph --phases fly crowd busy tnt`
(and `--phases edit` alone) builds the probe a second time with `-C force-frame-pointers=yes`, runs `perf record -g`, and prints the
inclusive and self shares per phase; the collapsed stacks come back to `U:/mcwt/reports/perf-<name>-aws-stacks/stacks-R-<phase>.txt`.
`python -I tools/scripts/perf_serve.py vm --vm aws --bots 12|32` does the same for the real `mc_serve` under the PT1 bot soak
(all threads; the tick thread's stacks in `stacks-tick.txt`). `python -I tools/scripts/perf_stacks.py incl|callees|callers|self FILE SYMBOL`
answers "what is below / above X" on those files. A phase without per-tick timing (`gen`, `save`) no longer breaks `perfbench.py`.

**BENCH-DET (2026-10-26): reading the bench on the shared AWS box.** The per-round mean tick used to be bimodal (about
15 ms and 22 ms on `survey-busy`, on both revisions). Cause: not the scene (entity counts, pending ticks, chunk counts,
the terrain pool's counters are identical in every round) but the other jobs on the 16-core VM: the 1-minute load
at the start of the rounds went 23 to 2 over one run, and the tick thread's cpu time followed it (busy 20.6 ms at load 23, 14.7 ms at load 3), i.e.
cache and memory-bandwidth contention, which cpu-time counters do not exclude. The method now:
- The probe counts the tick thread's **user-space instructions and cycles** per tick (`perf_event_open`, no libc crate;
  `perfbench.py` sets `kernel.perf_event_paranoid` to 2 through sudo). Instructions do not depend on the load: their
  total over a phase repeats within 0.01 to 0.1 % between rounds (fly 1 %: the tick thread sometimes computes a chunk
  inline that a worker would have had ready). **Decide on the `insn` rows and the `instructions` gain line**; the
  time and the cycles are a second opinion (cycles = instructions / IPC, and IPC drops under contention).
- `--max-load N` waits (up to 10 min) before each probe run until the 1-minute load average is at most N; the report's
  `loads` keeps the load at the start, before the wait and after each run. Use `--rounds 6`; the table also gives the
  gain of the best (least disturbed) round of each side.
- Each phase starts after `quiesce` (terrain pool idle, queued chunks in their region files), so a window has no leftovers
  of the previous one; the fixed seed, tick counts and queued input were already deterministic.
- Per-tick data: every run writes `ticks-<side>-<round>.csv` (phase, tick, cpu us, instructions, cycles); `remote.py perf` copies
  them to `U:/mcwt/reports/perf-<name>-<vm>-ticks/`. The `phase` line has the time distribution, the `insn` line the instruction
  distribution (mean, median, p90, p95, p99, max) per tick.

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

