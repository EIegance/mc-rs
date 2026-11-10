# SERVER-PLAN-3 - the next wave of server performance (plan, 2026-11-10)

Plan only: written from the code and the last profiles, with no new profiling run (the VM was full). Every gain below is an
estimate from the shares those profiles measured; the builder measures before landing. Earlier plans: `docs/SERVER_PERF.md`
(SP0-SP19, section 0 = the 2026-10-21 re-profile), `docs/research/PERF_SURVEY_2026-10-26.md` section 3,
`docs/extensions/perf/ROADMAP.md` S1-S8.

## 0. Where we are

**Landed since SERVER_PERF 0** (all lossless unless marked): SP11 synced-data slots (c119ed02c), SP12 path search memo + arena,
SP15 held heavy fields (7696c171a), PATH-PERF dense A* (3953655e6), PERF-5 class-filtered box queries (6f04f07c), PERF-6
liquid-free section skips (da5e0f9e), PERF-8 chunk NBT write (82813f738), WG-PERF-1 vein / spread tables (50e3bd181),
PERF-SERVER-TICK working-copy swap + `insert_absent` (944fdd00f), SHARED-CHUNK-PACKETS (c1e1addd7), SRV-FARM cross-search
path memo (52bdfcecf), SRV-RANDOM-TICK (fe8609f07), SRV-MOB-MOVE (fbc73c5a8 / b7b61ffb7), DORMANT-MOBS + crowd push cap
(SPX, default ON by the user, 794fceaa6).

**Measured and not landed** (do not re-propose): SP3 path window, SP6 light fast paths, SP8 vein dz table, SP13 cheaper
working copy (< 2 %), SP14 / PERF-4 bigger chunk lookup window (-2 % steady, +1 % loading: parked on its branch),
SRV-FARM-TICK (copy + swap 6-7 % is a ceiling that needs the read-view audit).

**Last shares we have** (inclusive % of the tick thread; sources in brackets):
- busy, 2 460 entities [survey 10-26]: AI 21.5 (`find_path` 15.3, before SRV-FARM's memo) | `tick_server` 19.8 (ticking-set
  rebuild 5.0, 3.3 after 944fdd00f) | `entity_map_tick` 12.0 (`SyncedData::update` 3.4, self 3.3, `current_into` 2.5) |
  `entity_working_copy` 7.4 | `entities_in_box_of` 7.1 and `apply_liquid_drag` 4.7 (both cut by PERF-5/6 since) | libc 9.0.
- farm 120 mobs [srv-farm-tick]: `tick_chunks` 26.7 (cut by SRV-RANDOM-TICK), `animal_tick_inner` 30.9 (cut by SRV-MOB-MOVE),
  copy + swap 6.4, push 4.7.
- soak 12 / 32 bots [SERVER_PERF 0.3, 10-21, before SP11/SP12/PATH-PERF]: `find_path` 29 / 14, `tick_server` 19 / 20,
  `entity_map_tick` 8.5 / 11.1, `poll_at` 3.8 / 6.0 (CFB8 1.7 / 3.3), `handler_tick` 6.2 / 7.0.
- fly (exploring) [survey 10-26]: `populate_chunk` 41.7 (`place_veins` 22.6), `unload_chunk_now` 17.6 (NBT cut by PERF-8
  since), `tick_block` 13.6 (fresh liquids), `update_light` 9.8.

**Step 0 (before item 1, S, no code):** one callgraph round on current main, `remote.py perf --vm gcp --rounds 1 --callgraph
--phases busy tnt crowd fly farm field forest convoy`, plus `perf_serve.py vm --vm gcp --bots 12` and `--bots 32`. It re-ranks
this list (the soak figures are three slices old). Reports to `U:/mcwt/reports/`.

**Rules for every item.** Core = behaviour-identical, no setting: `perf_probe --digest` equal per phase (packet stream, World
Random, LCG, counts), tick-thread instruction counts from `remote.py perf --vm gcp --rev A --rev B --rounds 5` (cycles too for
memory-bound changes, as PERF-SERVER-TICK showed), the ~2-3 % rule (smaller gains stay on their branch). SPX = a row in
`crates/mc-settings/src/registry.rs` with `.integrated("<server key>")` (the single-player switch, same default), default
OFF unless the user decides otherwise, `.at(U::World, "Simulation")` like `dormant_mobs`.

## 1. Ranked list

| # | id | kind | size | where it pays | expected gain (estimate) |
|---|---|---|---|---|---|
| 1 | SP3-TRACK: tracker tick on one entry | core | S-M | every scene with entities | busy / tnt +2..4 %, soak +2..3 % |
| 2 | SP3-SEND: encode once, viewer index, outbox keeps its buffer | core | S | many players | 1 player +1 %, 12-32 bots +3..6 % |
| 3 | SP3-WRITER: per-connection writer thread (SP7) + direct AES-NI CFB8 | core | M | dedicated server, many players | 32 bots +4..6 %, 100 players +12..19 % |
| 4 | SP3-ENTLOOP: entity loop with one lookup, unload removals in one pass | core | S | all; chunk-unload storms | +1..2 %; unload ticks much more |
| 5 | SP3-BE: block-entity loop (no-op walk, list, furnace, hopper, comparator) | core | S-M | bases with hoppers / furnaces | new `base` phase: +20..40 % of its BE time |
| 6 | SP3-SPAWNCOUNT: mob counts in one walk | core | S | many entities | busy +1..2 % |
| 7 | SP3-TICKSET: SP18, rebuild only the tree bins | core | M-L (Opus design) | many players | busy +1.5 %, soak 32 +2..3 % |
| 8 | SP3-POPSET: population writes through a cursor, proven no-op light skip | core | M | exploring | fly / crowd +3..6 % |
| 9 | SP3-ACTIVATION: entity activation range | SPX `entity-activation-range` | M-L | big loaded bases, farms far away | 20..50 % of far-entity time |
| 10 | SP3-HOPPERIDLE: idle hopper back-off with wake events | SPX `hopper-idle-backoff` | M | hopper-heavy bases | most of idle hopper time |
| 11 | SP3-DORMANT2: dormant mobs for more kinds | SPX `dormant-mobs-more` | M | mob farms, caves | farm +3..6 % on top of S8 |
| 12 | SP3-SLIM: smaller `Entity` (rare state boxed, then `PathMob` boxed) | core | L | mob farms | farm +1.5 % (step 1), up to +5 % (step 2) |
| 13 | SP3-TRACKPAR: parallel tracker (ROADMAP S2) | core | M-L | 2 000+ entities | only if `entity_map_tick` >= 8 % after #1-#2 |

Items 1 and 2 touch the same code and can be one builder slice. One server agent at a time (pace rule).

## 2. Items

### 1. SP3-TRACK - the tracker tick on one entry (core, S-M)
**Functions.** `EntityTracker::tracker_tick` (`crates/mc-server/src/tracker.rs:1736`), `tracked_mut` (:678),
`send_data_and_attributes` (:2026), `entity_map_tick` (:1716).
**Cost now.** For each tracked entity every tick, `tracked_mut(nid)` (a `JavaHashMap<Option<Tracked>, i32>::get_mut`: spread,
bucket, chain walk) runs about 20 times on the common path (49 call sites in the file; :1758, 1850, 1852, 1857, 1866, 1870,
1871, 1884, 1902, 1907, 1912, 1918, 1929, 1937, 1946, 1956, 1957, 1972, 1990, 1995, 2000 ...), and `world.entity_map[&eid]` 8
times (:1742, 1757, 1846, 1885, 1887, 1992, 2005, 2011). `e.base().clone()` (:1847) copies the 400-byte `EntityBase` per
entity per tick to read a dozen fields. Move packets are boxed (`Some(Box::new(..))`, :1947-1953): one allocation per moved
entity per send interval. `entity_map_tick` was 12.0 % of busy with 3.3 % self: the lookups are that self share.
**Change.** Take the `Tracked` out of its slot once (`Option::take`; the value is already an `Option`, the table's structure
and iteration order do not change) and pass `&mut Tracked` to the helpers; put it back before the two calls that look it up by
id (`tracker_update_players` :1863, the item-frame map path :1891). Read the entity once into a small struct of the fields used
(x, y, z, yaw, pitch, head, velocity, flags, vehicle, kind tests). Move packets as a stack enum instead of `Box<dyn Packet>`.
**Why identical.** A refactor of the same reads and writes in the same order; no map insert / remove; packets unchanged.
**Test / measure.** `perf_probe --digest` busy tnt crowd convoy farm field equal; `testpar.py --profile release -k tracker`
(the tracker oracle suites) green; `remote.py perf --vm gcp --rev A --rev B --rounds 5 --phases busy tnt crowd convoy`
(instructions and cycles).

### 2. SP3-SEND - encode once, find viewers by index, keep the outbox buffer (core, S)
**Functions.** `Net::send` (`crates/mc-server/src/lib.rs:835`), `tracker_send` (tracker.rs:695), `tracker_send_all` (:829),
`tracker_update_player` (:1357), `player_by_network_id` (:690), `Listener::write_out_net` / `send_raw`
(`crates/mc-server/src/netio.rs:363`, :128).
**Cost now.** `tracker_send` builds `players.key_list()` (a `Vec` per packet), then per viewer a linear
`self.players.iter().position(..)` (O(viewers x players)) and `Net::send`, which allocates a fresh `Out`, grows it by
doubling and encodes the packet again for every viewer. `tracker_update_player` scans the players twice (`any` :1363 and
`player_by_network_id` :1370) for each (entity, moved player) pair, and `entity_map_tick` makes those pairs for every tracked
entity times every player that moved 4 blocks (:1726). `write_out_net` takes the outbox with `mem::take` (:371), so each tick
regrows it from zero, `send_raw` encrypts that `Vec` and `wbuf.extend_from_slice` copies it again. In the soak sessions the
tracker's packets are most of the traffic (ROADMAP: velocity 21 396, rel-move 13 573, head 9 172, metadata 2 587).
**Change.** `Net::send_encoded(idx, id, &bytes)`; `tracker_send` encodes once into a reused scratch `Out` and appends the bytes
to each viewer (log mode: one `fnv`, the same `Sent` per viewer). A network-id -> player-index table (`PosMap<i32, usize>`,
rebuilt on login, logout and any reorder of `Net::players`) for `position` / `any`. Outbox: swap with a recycled buffer and
encrypt in place at the end of `wbuf` (`let n = wbuf.len(); wbuf.extend(..); enc.encrypt(&mut wbuf[n..])`).
**Why identical.** The same bytes reach each connection in the same order; the log-mode records are equal field by field.
**Test / measure.** Oracle / tracker suites (`testpar.py -k tracker -k chunk_map`); `perf_probe --digest` equal; the soak:
`perf_serve.py vm --vm gcp --bots 12` and `--bots 32` A/B (tick-thread instructions, MEMORY: judge by instructions).

### 3. SP3-WRITER - per-connection writer thread + direct AES-NI CFB8 (core, M; was SP7 / ROADMAP S1)
**Functions.** `Listener::write_out_net` / `send_raw` / `flush` / `flush_player` (netio.rs:363, :128, :201, :212),
`Cfb8::encrypt` (`crates/mc-net/src/cfb8.rs:49`).
**Cost now.** CFB8 encryption is serial by design: one AES block per output byte (`keystream` -> `encrypt_block_b2b`, the
`aes` crate's single-block entry with its CPU-feature dispatch per call). It runs on the tick thread with the socket writes:
`poll_at` 3.8 / 6.0 % at 12 / 32 bots (CFB8 1.7 / 3.3, write 0.8), ~0.19 % per player, so ~19 % at 100 players.
**Change.** (a) A writer thread per connection (or a small pool keyed by connection) owns `enc`, `wbuf` and the socket's write
half; the tick thread hands over each flush's plaintext bytes through a channel in order. Keep-alive timing: `keepalive_sent`
is stamped when the writer actually writes (send the stamp back, or keep today's "at hand-over" and note the < 1 ms
difference in a decision file). `close_after_flush` / `close_at` / `closed_at` become messages to the writer. (b) Independently:
`Cfb8` with the expanded round keys held and `_mm_aesenc_si128` called directly (x86_64 + `is_x86_feature_detected!("aes")`
once at construction, the crate path as the fallback): same keystream, no per-byte dispatch.
**Why identical.** Per connection, the same bytes in the same order; the server's state never reads the socket's progress
(the eager mid-tick flush `Net::flush_now` only needs "handed over"). The integrated server's memory connection is not
encrypted and is untouched.
**Test / measure.** `cfb8` unit tests (encrypt vs the plain reference, random lengths, both paths); a loopback test comparing
the byte stream of a recorded session with the writer on and off; the soak A/B at 12 and 32 bots plus a 64-bot run
(`mc_bot --churn`); tick-thread instructions must drop by about the CFB8 + write share.

### 4. SP3-ENTLOOP - the entity loop with one lookup per step, unload removals in one pass (core, S)
**Functions.** `World::tick_entities` (`crates/mc-core/src/world/entities.rs:710`), `tick_entity_with` (:854).
**Cost now.** (a) Each id in `entities_to_remove` runs `entity_order.iter().position(..)` and `entity_order.remove(p)`
(:733-736): O(n) twice per id, so a chunk-unload burst of k entities in a world of n costs O(k x n) memmove and compares
(fly / crowd / exploring soak). (b) The loop looks the same entity up in `entity_map` 5-6 times per step (:765, 766, 775, 778,
789, 795) and `tick_entity_with` 5 more (:858, 867, 873, 997, 1009); `PosMap` lookups are cheap but 10 x 2 500 entities x 20 Hz
is visible (busy libc / hash share).
**Change.** (a) Collect `entities_to_remove` into a `PosSet`, one `entity_order.retain(|id| !set.contains(id))` first, then the
same per-id side effects (map removal, `removed_network_ids`, `note_removed`, `bury`, notify) in the original list order.
Check first that none of those side effects reads `entity_order` (grep the 44 uses; `entity_notify(Removed)` reaches the
tracker hook). Java's `removeAll` also removes every occurrence; equal while ids are unique (assert in debug). (b) Read the
base fields the loop needs once per step (`vehicle`, `removed`, `in_chunk` ...) and pass them on; the two `spawn_animals` /
`spawn_npcs` checks share one match.
**Why identical.** Same remaining order, same side effects in the same order; lookups of unchanged entries return the same.
**Test / measure.** `perf_probe --digest fly crowd busy tnt` equal; a unit test that unloads chunks holding interleaved
entities and compares `entity_order` and the event log with the old loop; `remote.py perf --phases fly crowd busy`.

### 5. SP3-BE - the block-entity tick (core, S-M)
**Functions.** `check_block_entity_ticks` (entities.rs:818), `tick_be_list` / `be_list_add` / `be_list_remove`
(`crates/mc-core/src/world/hoppers.rs:80`, :61, :73), `hopper_tick` / `hopper_transfer` / `hopper_push` / `hopper_pull_at` /
`inventory_at_d` (hoppers.rs:772-858, :499), `furnace_tick` (`world/redstone.rs:948`), `analog_signal` (redstone.rs:1108).
**Cost now.** None of this is in the probe scenes (no hoppers or furnaces), so the shares are unknown; the code shows:
`check_block_entity_ticks` walks every loaded chunk's block-entity map every tick and every arm is empty (a debug-time check;
LLVM cannot drop a hash-map walk of unknown length); `tick_be_list` clones the whole list every tick (:81) and looks the chunk
up twice per entry (:83, :87); `be_list_add` / `be_list_remove` are `retain` over the whole list (O(n) per chunk load / unload
per block entity); an idle hopper (nothing to move, so no cooldown) runs every tick: `vec![(x, y, z)]` twice, `inventory_at`
of the facing and the upper cell, each falling through to `entities_in_box(None, ..)` (a `Vec`, then a kind filter with a
second map lookup per id) - two box queries per idle hopper per tick; `furnace_tick` clones the furnace with its inventory
every tick and writes it back even when nothing burns (:950, :983); `analog_signal` clones the inventory to count it
(:1113-1116) on every comparator update.
**Change.** `check_block_entity_ticks` under `cfg(debug_assertions)` (or removed: its arms are empty). `be_list` as an ordered
list with a position index and tombstones (compacted when a third is dead), so add / remove are O(1) and the loop walks a
snapshot length (entries added during the loop wait, as vanilla's pending list does). Hopper: no `Vec` for `me`; the two box
queries through `entities_in_box_of_by(.., MINECART, ..)` / `(.., ITEM, ..)` (PERF-5's class lists, same ids in the same
order: the kind filter becomes the class mask plus the same `variant` / `removed` test). The `World.random` draw for a
random minecart stays exactly where it is (only when carts were found). Furnace: return before the clone when
`fuel_time == 0 && cook_time == 0 && !furnace_can_cook` (that tick only writes `cook_time = 0`, no lit change, not dirty).
`analog_signal` counts from a borrowed slice.
**Why identical.** Every skipped path is shown to write nothing; the box queries return the same ids in the same order
(PERF-5's equality test covers the masks); the list keeps its order.
**Test / measure.** New probe phase `base` in `crates/mc-server/examples/perf_probe/main.rs`: 300 hoppers (chains into
chests, 100 idle with nothing above, a minecart line under 20 of them), 50 furnaces (half idle), 40 comparators, an item
sorter fed by droppers; `--digest` of `base` and the existing phases equal; the oracle hopper / furnace / comparator suites
(`-k hopper -k furnace -k comparator -k furnhop`); `remote.py perf --phases base busy`.

### 6. SP3-SPAWNCOUNT - the natural spawner's mob counts in one walk (core, S)
**Functions.** `natural_spawner_tick` (`crates/mc-core/src/world/spawner.rs:210`, the count loop :244-254),
`split_monster_counts_in` (:181), `category_counts_by_region` (:296).
**Cost now.** Every tick (monsters; creatures every 400) each of the 4 categories walks the whole `entity_order` with a
`PosMap` lookup and a match per entity: up to 4 x n lookups per tick (10 000 with 2 500 entities), plus another walk for the
split cap when it is on.
**Change.** One walk at the start of the pass fills all category counts (and the split pair); after each category's attempts,
add the categories of `entity_order[len_before..]` (the mobs that pass spawned). Nothing removes entities from the list during
the spawner, and `persistent` of an existing entity does not change there (assert in debug: recount and compare).
**Why identical.** The counts read at each category are the same numbers the full walk would give.
**Test / measure.** Debug recount assertion over the busy / field / farm phases; `--digest` equal; `remote.py perf --phases busy
field`. Below 2 % on its own: land it with #4 if it measures small.

### 7. SP3-TICKSET - SP18 without reuse: rebuild only the tree bins (core, M-L, Opus design first)
**Functions.** `tick_chunks` (`crates/mc-core/src/world/tick.rs:276`), `fill_ticking_set` (:117), `fill_spawn_set` (:142),
`IdentityHashes::next` (:62), `mc_jvm::JavaHashMap` tree bins.
**Cost now.** Both chunk sets are cleared and refilled every tick: 225 cells per player (radius 7) and 289 for the spawner
(radius 8), each with an identity draw; `ChunkPos::hash_code` is `x ^ z`, so a square has few distinct hashes, its buckets
become tree bins ordered by identity, and the `TreeBin` inserts are the cost (5.0 % of busy before 944fdd00f, 3.3 % after;
4.7 % at 32 bots).
**Why not plain reuse.** The iteration order inside a tree bin depends on the identities drawn this tick (`putTreeVal` links a
node after its tree parent, `moveRootToFront` after balancing), so reusing last tick's set changes the order and the
`--digest`. A pure identity function of (x, z) would make reuse possible but changes our output (not vanilla's: HotSpot's
values are arbitrary): that is a user decision, not core.
**Change.** When the players' chunk centres and the table capacity equal last tick's, the key sequence, the bucket of every
key and the order of every plain (list) bin are the same: keep them. Draw this tick's identities in cell order (the same number
of `next()` calls), and rebuild only the treeified bins by replaying their members' inserts, in insertion order, with the new
identities. Needs a `JavaHashMap::rebuild_tree_bins(..)` API and the proof that no resize happens (same size, same capacity).
**Test / measure.** `set_fill_tests`-style test: 1 000 random player layouts over several ticks, entries and `key_list()` order
equal to the plain refill; the oracle ticking-order suites; `remote.py perf --phases busy crowd` and the 32-bot soak.

### 8. SP3-POPSET - population writes through a cursor, with a proven no-op light skip (core, M)
**Functions.** `VeinFeature::place_from` (`crates/mc-core/src/feature.rs:43`), `World::set_block_with_metadata`
(`crates/mc-core/src/world.rs:2360`), `check_light` / `update_light` (world.rs:2899, :3016).
**Cost now.** Each new ore cell is `get_block` + `set_block_with_metadata(.., 2)`: `chunk_at`, `set_block_in_chunk`,
`check_light` (two `update_light`, each `is_area_loaded(17)` + `get_light` + `find_light`), `changed_blocks.push`,
`observers_saw`. `place_veins` was 22.6 % of `fly` (10-26, before WG-PERF-1, which measured the light behind each ore set at
~5 % of the chunk pipeline and left it for want of a proof).
**The proof.** For a cell whose old and new blocks are both opaque (opacity >= 15), emit no light, have no block entity and no
added / removed callback, and that lies below its column's height (`y < height_map`, so `has_sky_access` is false): after the
write, `find_light` returns 0 for both light types (the opacity cut); if the stored sky and block light of the cell are both
0, each `update_light` ends at `wanted == current` with no queue work, and a false `is_area_loaded` also does nothing. The
check reads those facts at run time, so no assumption about stored light is made. Only on the vanilla path: not with
`server_relight` (its engine records the cell) and not for a band row (`band_relight_cell`).
**Change.** A cell writer for features (`World::feature_cursor`): the resolved chunk / section of the last cell, `get_block`
through it, and for the opaque-to-opaque class the writes `set_block_in_chunk` makes (block, metadata, the gap-column flag of
`propagateSkylightOcclusion`), `changed_blocks` and `observers_saw` as before, `check_light` skipped only under the proof.
Any other cell, or a cell outside the cached chunk, takes today's path. Start with veins; dirt / gravel / clay blobs next.
**Test / measure.** Extend `tests/vein_equiv.rs`: reference path vs cursor over random seeds and positions, comparing blocks,
metadata, both light arrays, height maps, gap flags, `changed_blocks` and the generator Random; the wgbench hashes of the four
seeds unchanged; `--digest fly crowd` equal; `remote.py perf --phases fly crowd`.

### 9. SP3-ACTIVATION - entity activation range (SPX `entity-activation-range`, default off, M-L)
**Functions.** `tick_entities` / `tick_entity_with` (entities.rs:710, :854), `animal_tick` and the goal selectors.
**Why it is not lossless.** Vanilla ticks every entity whose 65 x 65 block area is loaded (:875), i.e. everything within the
view distance (10 chunks = 160 blocks), at full rate. Persistent animals in pens, villagers, item frames, minecarts and farm
mobs far from every player cost the same as those beside them.
**Change.** Like Spigot's activation range: an entity farther than N blocks (sliders: monsters 32, animals 32, villagers 32,
misc 16) from every player runs a reduced tick (age, despawn check, fire / void damage, movement already in progress, being
pushed) and its full tick only every k ticks (or when hurt, burning, riding, a projectile, a falling block or primed TNT, a
player-owned pet, a mob with a target). Never inactive: players, projectiles, TNT, falling blocks, boss mobs, entities with
a rider. Farm rates far from players drop: the hint says so.
**Settings.** `entity_activation_range` (off) + `activation_range_monsters / animals / misc` sliders; `.integrated(..)` for the
single-player switch; `.at(U::World, "Simulation")`.
**Test / measure.** Off: `--digest` equal on every phase (the switch is the only branch). On: a test that an inactive cow still
despawns / burns / takes void damage, that a hit wakes it the same tick; new probe phase `pens` (400 animals and 40
villagers 64-150 blocks from the player) A/B with the row on and off.

### 10. SP3-HOPPERIDLE - idle hopper back-off (SPX `hopper-idle-backoff`, default off, M)
**Functions.** `hopper_tick` / `hopper_transfer` (hoppers.rs:772, :789).
**Why it is not lossless.** Vanilla sets the 8-tick cooldown only after a move; a hopper with nothing to do retries every
tick, so its pick-up from the cell above happens on the first tick an item is there.
**Change.** After a failed transfer the hopper sleeps up to 8 ticks; it wakes at once on: a block change or neighbour update of
its own, facing or upper cell, an inventory change of the source or target block entity (`inv_mark_dirty`), an item entity or
minecart entering its upper cell (the entity's section move already knows the cell: check the column's hopper set). Visible
only as up to 8 ticks of delay for cases the wake list misses.
**Settings.** `hopper_idle_backoff` (off), `.integrated("hopper-idle-backoff")`.
**Test / measure.** Off: `--digest` and the hopper oracle suites unchanged. On: wake tests (item dropped on an idle hopper is
taken the same tick; a chest above filled by a player is pulled the same tick); `base` phase A/B.

### 11. SP3-DORMANT2 - dormant mobs for more kinds (SPX `dormant-mobs-more`, default off, M)
**Functions.** The dormant gate of S8 (`docs/decisions/pending/dormant-mobs.md`): today zombies and creepers only.
**Change.** Extend the same "the path memo answers the same again" gate to skeletons, spiders and zombie pigmen (not
endermen: they teleport), and to penned animals with no tempt / breed / follow target (their wander goal: a failed or
repeated path in a sealed pen). Wake rules as S8 (damage, fire, block / stamp change, player within 10, target moved, 20-tick
re-check). A separate row because the user set `dormant-mobs` ON for zombies / creepers; folding the new kinds in would change
that default's behaviour (the user may merge them).
**Test / measure.** Off: digest equal. On: S8's wake tests per kind; probe `farm --mobs 120` with mixed kinds and a new
`pen` layout (200 cows in 4 pens), A/B.

### 12. SP3-SLIM - a smaller `Entity` (core, L, two steps)
**Functions.** `entity_working_copy` / `tick_entity_with` swap (entities.rs:1027, :997), the `Entity` enum
(`crates/mc-core/src/entity.rs`).
**Cost now.** `size_of::<Entity>()` = 3 648 bytes (= `PathMob`: `LivingBase` 1 856, `EntityBase` 400, `dmd` 384, `horse` 232,
`vil` 136, `MobBase` 152; srv-farm-tick). The copy reads a cold 3.6 KB per mob and the swap moves 4 x 3.6 KB: 6.4-7.3 % of the
farm tick at 50-300 mobs.
**Change.** Step 1 (S-M): box the rare state (`dmd`, `horse`, `vil`: about 2 900 bytes left) and a field-wise
`MobBase::clone_from`: ~1-1.5 %, under the 3 % rule alone; land only with step 2 or if the re-profile shows more. Step 2 (L):
`Entity::PathMob(Box<PathMob>)` so the swap moves a pointer and the entity table is denser (`find` 5 % in the farm); 884
`Entity::PathMob(` sites in three crates (mechanical: most matches bind `c` and use it through auto-deref; constructors
wrap in `Box::new`).
**Why identical.** Layout only.
**Test / measure.** Whole test suite + `--digest` every phase; `remote.py perf --phases farm field busy --probe-args "--mobs 300"`.

### 13. SP3-TRACKPAR - parallel tracker (core, M-L; ROADMAP S2)
Unchanged from ROADMAP S2 (per-entry deltas on a pool into outboxes, merged in entry order). Start only if `entity_map_tick`
is still >= 8 % of busy / tnt / soak after #1 and #2: those two remove most of its serial overhead, and the pool's merge cost
is fixed.

## 3. Looked at and left out

- `check_border_light` / `chunk_light_gaps` (tick.rs:484, :583): up to 8 columns of `check_light` per fresh ticking chunk per
  tick for 512 ticks; 1.7-2.3 % in the soak. The light functions themselves were SP6 (no gain); a "no-op" proof as in #8 does
  not hold for air cells.
- Explosions: rays and exposure were PERF 10; nothing new seen.
- Item merging (`item_merge_nearby`, `world/items.rs:448`): already every 25 ticks or on a cell change, through the ITEM class.
- Redstone wire (`wire_update_power`, `world/redstone.rs:315`): its `JavaHashMap` order is observable; no profile shows it.
- Threaded population, per-region parallel ticks (S4): not identical (SERVER_PERF 0.6, ROADMAP); S4 stays an SPX question for
  the user.
- `ChunkLookup` window (SP14 / PERF-4): measured twice, parked.

## 4. Order

Step 0 re-profile -> #1 + #2 (one slice) -> #3 -> #4 + #6 -> #5 (with the `base` phase) -> #8 -> #7 (Opus design, then a
builder) -> #12 if the re-profile still shows the copy at >= 5 % of farm. SPX items #9-#11 go to the user as one
questionnaire (rows, defaults, ranges) before any builder starts; #13 last and only on evidence.

## User decisions (2026-11-10)

- Items 9-11 (activation range, idle hopper back-off, more dormant mobs): **build as SPX rows, default off**, each with a single-player
  switch. The lossless items go first.
