# P7-14 v2: `server-relight` as a Starlight-style engine (Opus, 2026-10-21)

The user rejected SRL-2..4 on 2026-10-21 ("there has to be a better way"). That design left vanilla's engine running, then
had a corrector find the stale light and patch it. It cost too much: edit mean 0.96 -> 8.7 ms a tick, crowd 38.0 -> 46.7 ms,
+40 % bytes. **New goal:** with the option on, the server's light is correct the first time. It costs no more than
vanilla's engine, and clients get it through the normal sends. Option off = byte-identical vanilla (unchanged rule).

## 1. What the reference mods do (read, reimplemented from understanding, no code copied)
**Starlight** (Spottedleaf, PaperMC/Starlight, LGPL-3.0; github.com/PaperMC/Starlight, TECHNICAL_DETAILS.md; sources
`StarLightEngine`, `SkyStarLightEngine`, `BlockStarLightEngine`) replaces the engine outright:
- Light nibbles live with the chunk. A chunk is lit once, at its LIGHT stage, after its blocks are final. No light work
  happens during generation and there is no later fix-up pass, so stale light cannot exist.
- Two FIFO queues of `long`: position (`x | z<<6 | y<<12`, relative to a 5x5-chunk cache around the centre chunk), level
  (4 bits), a 6-bit direction set (not back where it came from) and flags. WRITE_LEVEL restores a source; RECHECK skips an
  increase whose cell changed since it was queued.
- Increase: a neighbour already at `level-1` or more is skipped without reading its block. Otherwise
  `target = level - max(1, opacity)`; if it is brighter, write it and queue it.
- Decrease: a neighbour brighter than `target` has another source and goes to the increase queue with RECHECK. An
  emitter neighbour goes back in as a WRITE_LEVEL source. Every other neighbour is set to 0 and queued for decrease. The
  increases run after all decreases.
- A changed block is a "checkBlock" (source value, decrease of the old, increase if a source); one run per chunk's batch.
- Sky: a column walk from above the highest non-empty section, seeding 15s only where they can spread. A heightmap skips
  neighbours that are already 15. A covered column becomes 15-level removals down the column.
- Loading: an edge check compares both sides of each chunk border with `calculateLightValue`, and mismatches become
  checkBlocks. Light never goes into a chunk that is not loaded or not lit.
- Speed: about 7x fewer light reads and up to 40x fewer block reads than vanilla per update, no hash-map queues/dedup.

**Phosphor** (jellysquid / Angeline, 1.12 Forge `me.jellysquid.mods.phosphor`, LGPL-3.0 per README; mirror
github.com/Stonebound/phosphor-forge `1.12.x/stable`; CaffeineMC/phosphor-fabric) keeps vanilla's model and fixes its engine:
- `checkLightFor` only schedules. A flush runs before any light read (`getLightSubtracted`), before a chunk packet is built
  (`SPacketChunkData.calculateChunkSize`) and on tick.
- Queues are bucketed by level and run brightest to darkest, both directions in one pass. Writing the new value when a
  cell is queued deduplicates it. There is no 17-block cut-off and no 32768 cap.
- Light work cut short by an unloaded neighbour leaves a per-chunk flag: 2 types x 4 sides x 2 halves x in/out, saved as
  `NeighborLightChecks`. The checks are replayed when that neighbour loads.
- `initChunkLighting` once the 3x3 is loaded (`isLightPopulated` waits); `initSkylightForSection` instead of `generateSkylightMap`.

## 2. Vanilla 1.6.4 (our port, `world.rs` / `world/tick.rs`) and why it is slow and stale
- `updateLight` (the port's `update_light`) handles one cell per call. Every queued cell calls `findLight`, which reads
  6 lights and 1-6 blocks. It gives up outside a loaded 17-area, at Manhattan distance 17 and at 32768 entries.
- One block change runs `checkLight` (2 calls) plus `updateHeightMap`: the column rewrite, `onHeightMapChanged` (lo..=hi
  calls) and five `updateSkyLight` columns of lo..hi calls each.
- Generation writes sections and `populateHeightMap` lights columns straight down only. Population relights each
  `setBlock` (24 % of fly time, PERF.md row 3). The setBlocks the 17-area skips stay stale.
- `lightGaps` runs sky updates per column over the 33x33 area. `checkBorderLight` runs 8 columns x 16 cells of
  `checkLight` a tick for each ticking chunk, 512 ticks per chunk. Both repair late, slowly and never completely.

## 3. Chosen design: engine replacement under the option (Starlight model, Phosphor batching points)
Phosphor-style fixes inside vanilla's engine would keep its per-cell `findLight` cost and its chunk-border problems.
Starlight's model removes both. **On = our engine owns all light of lit chunks. Vanilla's light code does not run.**
- **Lit state** (`Chunk.light_lit`, not saved in slice 1). A chunk becomes *light-ready* when it and its -x, -z and -x-z
  neighbours are loaded and populated: population writes at +8, into cx..cx+1, cz..cz+1, so its blocks are then final.
  - **Initial lighting:** clear both layers of its sections (sky 15 at y >= height). Seed sky only where a 15 can spread:
    y in [h, max neighbour h), plus the cell (x, h, z) downward. Seed emitters. Pull the border light (> 1) of lit
    neighbours inward, then run the increases. The run may raise lit neighbours. Unlit chunks are absent: never read,
    never written.
  - This is exact by monotonicity: before, the neighbours received nothing from or through the chunk.
  - Ready chunks are queued: after a population (the 2x2 it wrote), a disk load and a generation. They are lit at the end
    of the outermost `chunk_at` / population (Phosphor's "before it can be read"), in queue order. Deterministic.
- **Block change in a lit chunk** (`set_block_with_metadata` -> `check_light`). `update_height_map` keeps vanilla's heights
  code. Its sky rewrite, `onHeightMapChanged` and the five `updateSkyLight` are replaced by a column change: opened cells
  are set to 15 and increased; covered cells are set to 0 with 15-level decreases. Then a checkBlock runs for both layers
  and the queues drain before `set_block` returns, so mid-tick readers (spawning, grass, snow) see final light.
  - No cut-off and no cap. Changes in unlit chunks do no light work.
- **Vanilla light passes off when on:** `check_border_light`, `chunk_light_gaps` and the random `check_light` near a
  player become no-ops for light. The random draws stay (the tick's Random sequence is untouched).
  `relightBlock`-style section creation inits the new section's sky (15 above the height) instead of rerunning
  `populate_height_map`'s sky fill. The heights still follow vanilla.
- **Missing sections** keep vanilla's implicit value (sky 15 at or above the height, else 0; block 0). The engine creates
  a section only to store a brighter value, as vanilla's `setLightAt` does, but without `populateHeightMap`.
- **Data:** a window of 3x3 `&mut Chunk` (`HashMap::get_disjoint_mut`; a run never reaches further than 15 blocks past
  the centre chunk) and one `u64` queue entry per cell: x and z local to the window (6 bits each), y (8), level (4),
  direction set (6), flags (WRITE, RECHECK). The queue buffers are reused across runs. Opacity and emission come from
  `relight::opacity_of` / `source`, the `findLight` rules, so the fixed point equals `relight::Dense::relight_all`.
- **Unloaded neighbours:** a run neither reads nor writes them. A lit chunk that later meets a newly lit neighbour gets
  the pull/push of that neighbour's initial lighting. Loaded from disk (slice 2 adds the NBT tag `SrlLit`; vanilla ignores
  it and drops it when vanilla re-saves, which forces a relight) -> an edge check against lit neighbours, as Starlight.
- **Clients:** engine writes that change a value feed SRL-3's per-chunk section marks.
  - Initial lighting happens in the tick of the population that made the chunk ready, before `chunk_map_tick`. Its
    sections ride vanilla's own 64-change Packet51 for that population; slice 3 ORs the marks into its mask.
  - Other marks go through SRL-3's settled, throttled non-full Packet51 pass.
  - Slice 3 also drops marks the client recomputes itself (block-change runs within 14 of the change, inside every
    watcher's view minus 2), checked by replaying the packets into a vanilla-engine client world.
  - Unlit edge chunks are still sent the vanilla way: same view, same packets.
- **Determinism:** FIFO queues, chunk queues in insertion order, no threads, no time budget. Light reads by game logic
  follow the corrected values; this is the intended behaviour change.

## 4. What happens to SRL-1..4
- Keep: SRL-1 option plumbing, `relight.rs` (`Dense` reference + tests), SRL-3 marks, resend pass and its tests, and
  SRL-4's client check scripts, `srl4_bench.rs` and the removal of the client relight checkbox.
- **Remove in SRL2-1:** the SRL-2 corrector (suspect queue, scans, re-seeds, budgets, `Window` / `WorldGrid`, T1-T5
  hooks in `update_light` / `chunk_update_sky_light` / lightGaps / generation / load / population, `server_relight_drain`)
  and SRL-4's height-change trigger. With the engine in, nothing needs correcting.

## 5. Expected cost (to be proven by the A/B)
- **Edit:** a vanilla block change costs about 10-60 `findLight` calls of 7-12 reads each, plus the column rewrites. The
  engine costs one checkBlock per layer, plus the column's decreases/increases with skip-before-block-read. Expect
  <= vanilla: about 1 ms/tick against vanilla's 0.96, instead of SRL-2's 8.7.
- **Crowd / generation:** the engine drops population relighting (the setBlocks of unlit chunks are free), `lightGaps` and
  `checkBorderLight`. It adds one initial lighting per chunk: about 0.2-0.5 ms, mostly sky under overhangs and trees.
  Expect crowd <= vanilla's 38.0 ms, against 46.7.
- **Bytes:** without the corrector's churn, resends are the ring-2 sections touched when a new ring is lit, plus late
  edge light. Expect +5-15 % before slice 3 and about +5 % after.

## 6. Test plan
1. **Exactness** (`mc-core/tests/server_relight.rs`, rewritten): seed-3 spawn with the option on, from generation.
   - Every lit chunk whose 3x3 is lit equals `Dense::relight_all` of its 3x3 (blocks, stored heights).
   - The same after 500 random block changes (columns opened and covered, emitters, glass, leaves, water) and after the
     area is extended by flying out.
2. **Only light:** blocks, metadata, heights, entities, ticks and the world Random are unchanged by the engine,
   compared against an off run's state at the same tick. Off and on draw the same Random sequence.
3. **Off = vanilla:** the full suite, a counter showing no engine work when off, and the oracle `worldlightorigin`
   port run byte-identical.
4. **Perf A/B:** `srl4_bench` crowd + edit on aws, interleaved, off vs on, with mean, p95 and bytes.
5. Slice 3: received light. The SRL-3 replay, then the vanilla client run (`check_server_relight_clients.py`).

## 7. Slices
| Id | Size | Model | Content |
|---|---|---|---|
| SRL2-1 | L | Opus | engine (`world/light_engine.rs`), lit state, readiness, hooks, vanilla passes off, SRL-2 removal, tests 1-3, A/B |
| SRL2-2 | M | Sonnet | `SrlLit` NBT tag (on only) + edge check on load; test save/unload/reload == recompute; vanilla resave forces relight |
| SRL2-3 | M | Sonnet | client: marks into the 64-change mask, in-band exemption, replay received-light test, vanilla client check, bytes A/B |
| SRL2-4 | S-M | Sonnet | perf: opacity/emission tables, column skip of 15s, `remote.py mutate`, SERVER_PERF section 3 numbers |

## 8. Done 2026-10-21: SRL2-1 (`world/light_engine.rs`, `world/relight_ext.rs`) and SRL2-3's mark policy (`chunk_map.rs`)
- The engine follows sections 3 and 4. It shares no code with `relight::Relighter`: a 3x3 window of raw section pointers, `u64`
  entries (x, z, y, level, direction set), skip-before-block-read, opacity/emission tables equal to `findLight`. Lit state is not
  saved (SRL2-2). SRL-2's corrector and SRL-4's height trigger are removed.
- Marks have three kinds:
  - **Out of band** (an initial lighting, only the sections that changed; a border check): rides vanilla's 64-change Packet51
    when one goes out, otherwise SRL-3's resend.
  - **In band** (a block change, no height moved): vanilla's client relights it itself. It is dropped in the tick it goes
    out, unless a watcher has the chunk within 3 of its view's edge (`updateLight` bails out); then it becomes out of band.
  - **Lazy** (a height moved): the client has no `lightGaps`. It is sent after 40 quiet ticks, at most every 100 ticks.
- Tests:
  - `mc-core/tests/server_relight.rs`, 8 tests: every chunk with a lit 3x3 equals `Dense::relight_all` after generation, after
    500 changes, after a 40x40 roof twice, after unload/edit/reload, after switching on a vanilla world (no block, meta,
    height, entity or Random change), and in the Nether.
  - `srl3 lightorigin_client_light`: the client model now applies 52/53 with vanilla's engine. Stored light has 0 wrong cells.
    Received light has 207 wrong cells (vanilla leftovers after in-band changes) against 106609 off; the test asserts <= 1 %.
- Micro (aws release): an initial lighting takes 0.069 ms a chunk (the corrector's re-seed took 0.92). A block change takes
  0.016 ms against vanilla's 0.070. `srl4_bench` A/B, 3 interleaved rounds, wall ms a tick, off -> on:

  | Scenario | Mean | p95 | Engine | Bytes |
  |---|---|---|---|---|
  | crowd | 38.00 -> 38.26 | 89.37 -> 88.02 | 0.70 ms | 24.74 -> 29.13 MB |
  | edit (4 digs/fills a tick) | 0.96 -> 1.18 | 2.09 -> 2.53 | 0.065 ms | 0.70 -> 1.25 MB |
- The engine costs less than vanilla's; what remains is resends. In edit, the lazy resends of heights changed every tick cost
  +0.22 ms (zlib of +0.55 MB). Next: SRL2-2, then tune `LIGHT_LAZY_*` or drop lazy marks for single digs.
