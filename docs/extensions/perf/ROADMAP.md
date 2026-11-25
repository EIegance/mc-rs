# PERF-ROADMAP - lossless performance techniques, client first (2026-11-06)

User 2026-11-05: "we own the game, engine and pipeline ... a million nearly lossless techniques". This plan ranks the
techniques that keep the picture byte-identical and the behaviour identical (every item says how), client first
(priorities: fps dips while chunks stream, mob-farm entity cost, steady frame time on weak iGPUs), then the server.
Shipped work is not proposed again (PERF-1..8, PERF-GEN-1..3, PERF-STREAM/-2, PERF-ENT-FARM, SOD-5..22b, SP1-SP12,
PATH-PERF, HZ-1..5, EMU-RT, mimalloc, 1 ms timer). Sources: the four user flight records below, the decision files
`docs/decisions/pending/perf-*.md`, `sod*.md`, `emu-rt-render-thread.md`, `docs/SERVER_PERF.md` 0.3-0.6,
`docs/research/SODIUM_GAPS.md` 4.

## What the records say (user PC, Vulkan, 2560x1440)

| record | build | setting differences | work avg / median / p99 (us) | world | named in world | unnamed | entities | gpu | rt_busy |
|---|---|---|---|---|---|---|---|---|---|
| 11-04 15.44 | 0.6.30 | RD 32, no stage table | 16 353 / 15 130 / 22 232 | - | - | - | - | - | - |
| 11-04 17.12 | 0.6.31 | RD 32, dyn lights off | 623 / 514 / 4 213 | - | - | - | - | - | - |
| 11-05 12.00 | 0.6.32 | RD 20, dyn lights Fancy, blend 5, mip 0 | 2 881 / 1 561 / 9 465 | 2 577 | ~1 350 | **~2 700** (last 120 frames) | 561 (1 157-1 750 at the farm) | 457 | 967 |
| 11-05 12.10 | 0.6.32 | same + mip 1, aniso 4, SMAA | 4 119 / 4 258 / 8 711 | 3 754 | ~1 430 | **~2 400** | 1 098 | 1 165 | 1 230 |

Readings:
1. **The main thread is the limit**, not the GPU or the render thread (gpu 0.5-1.2 ms, rt_busy 1.0-1.2 ms, main 4.1 ms;
   emu_wait 0, rt_fence 2 us). Every client item below is ranked by main-thread time first.
2. **~2.4-2.7 ms of `world` is in no named span** in every frame near the farm (steady, it does not follow the entity
   count: 2.37 ms at entities 1.25 ms, 2.91 ms at 2.0 ms). The `w_*` sub-stages (3c0505c89) that name it are in build
   0.6.33 and later; the 0.6.32 records predate them. Suspects, by the code: `w_blockent` (every loaded block entity is
   filtered twice a frame, chests within 64 blocks drawn dry when hidden, `Sig::of` over all 1 681 columns three times a
   frame), `w_water` (the sorted translucent layer is drawn twice: colour then depth), `w_update`, `w_prep` (32 Fancy
   dynamic lights). PERF-ENT-FARM's repro did not reproduce it (0.3-0.5 ms unnamed), so it is in the user's world content.
3. **Tick frames cost +2.4 ms** (12.10: 6 526 vs 3 892 us; `ticks` 1.36 ms, of which `net_tick` 0.98 ms, 333 entities on
   the server, the session's packets dominated by 28 velocity 21 396, 31 rel-move 13 573, 35 head 9 172, 40 metadata 2 587).
4. **With mipmaps on, the terrain span jumps from ~0.07 ms to 0.8-1.16 ms on every tick frame** (12.10, mip 1: rows
   905091, 905440, 905492...; 12.00, mip 0: 0.10 ms on its tick frames). Cause in the code: `WorldRenderer::atlas_sprites_changed`
   (`render_world.rs:1136`) rebuilds the whole mip chain of every animated sprite that advanced (`Atlas::sprite_mips`:
   `fill_transparent` + `mip_chain` with the alpha-coverage search) on the CPU, inside the terrain pass (`anim_lazy` catch-up,
   `render_world.rs:2061`). A farm is full of water and lava sprites.
5. **Item frames / paintings dominate the drawn list**: "Hanging" is 3 180 of 3 840 entity-draw lines in 12.10 (~53 a frame,
   the log keeps at most 64) and 900 in 12.00; some at 90 blocks. Hanging entities are not `skip_safe` (PERF-ENT-FARM), so
   they are drawn or drawn dry every frame.
6. The 15.44 record (16 ms frames) had no stage table; its lead (the 15.6 ms Windows timer) is fixed (af07c0088). The 17.12
   record (0.6 ms frames at RD 32, no farm, dynamic lights off) shows the standing frame is fine; the cost is content.

## Ranked table

Gains are main-thread ms per frame on the user's PC unless noted; "tick frame" = the 1 in ~12 frames (at 240 fps) that runs
a client tick. Effort S < 1 day of a builder, M 1-3 days, L a week+. **D** = needs the user's decision.

| # | item | lane | expected gain | effort | risk | measure |
|---|---|---|---|---|---|---|
| 1 | **C1 Name the unnamed world time** (record from >= 0.6.33 at the farm; then cut the stage it names) | client | finds 2.4-2.7 ms/frame (60 % of the frame) | S (+ the cut) | none | F3+R record, `w_*` columns |
| 2 | **C2 Animated sprites: mip chains made once per strip frame** | client, streaming/iGPU | -0.8..1.1 ms on every tick frame with mips on | S | low | flight `terrain` on tick frames; atlas bytes equal test |
| 3 | **C3 Block entities: skip / dry / draw verdict + a section index of block entities** | client, farm/base | -0.1..2 ms (suspect of item 1) | M | low-med | `w_blockent`; `MC_GFX_DIFF` gate |
| 4 | **C4 Hanging entities: skip-safe, culled to their wall's side, static draw cache** | client, farm/base | -0.2..0.6 ms in bases (53+ a frame) | M | low-med | `ent_wet/dry/skip`, entity_skip_diff |
| 5 | **C5 Client tick: typed packet decode off-thread, dense entity table, no per-tick vectors** | client, tick frames | -0.5..0.8 ms per tick frame (net_tick 0.98 + entity tick) | M | low | flight `ticks` / `net` on tick frames |
| 6 | **C6 Entity-movement batch packet (proto2)** **D** | client + server | client net_tick -40..60 %; server tracker sends -30 % | M | med (protocol) | flight `net`; server instructions |
| 7 | **C7 Toroidal render window + leftover chunk-apply work on the decoder thread** | client, streaming | spikes: sort_chunks 1.2-1.6 ms / 16 blocks at RD 32 -> ~0.1; chunk apply ~1.5 -> ~0.8 ms a chunk | M-L | med | `load_hitch_bench.py` max / p99 |
| 8 | **C8 Parallel entity prepare** (model walk + hidden-box proofs on a worker pool, merged in draw order) | client, farm | visible farm: entities 1.1-1.7 -> ~0.5 ms | L | med | `farm_repro.py`, `occl_open`, n1_mobs |
| 9 | **C9 Self-check audits on a rotating sample** **D** | client, streaming | RT -15 % at RD 32; main -0.5..1 ms every 3rd streaming frame | S | none (checks stay, slower to fire) | gen_bench RD 32, rt_busy |
| 10 | **C10 HUD / GUI command stream cache** | client, steady | -0.1..0.15 ms every frame (gui 0.19-0.2 ms) | M | low | flight `gui`; look gate |
| 11 | **S1 Per-connection writer thread (SP7: CFB8 + socket writes)** | server | +4 % at 32 bots, +12 % at 100 players | M | low | `remote.py perf`, instructions |
| 12 | **S2 Parallel entity tracker** (deltas per entry on a pool, sends in the original order) | server | entity_map_tick 8-20 % of the tick -> ~1/3 | M-L | med | perfbench busy / tnt / soak |
| 13 | **C11 SIMD section cull** (f64x4, same operations) | client, steady | cull 0.13-0.17 -> ~0.05 ms | S-M | low | flight `cull` |
| 14 | **S3 Ticking-chunk set rebuilt only on a player-chunk change (SP18)** | server | ~4 % busy / soak | M (Opus design) | med (identity-hash order) | oracle suite + perfbench |
| 15 | **C12 Particle store without boxes** (SoA / slab, same update order) | client, fx | fire fields: ~80 -> ~30 ns a particle | M | low | `part_storm`, fx bench |

Below the line (later or conditional): C13 GPU per-pass timestamps in the flight record (S; prerequisite for any iGPU
GPU work), C14 SOD-13 mesh / task shaders (L, waits for an iGPU record), C15 a second recording thread for the render
thread (L; only when `rt_busy` becomes the longer side - today it is 1.2 vs 4.1 ms), S4 per-region parallel server tick
(**not lossless**, SPX extension, **D**), S5 SP14 chunk lookup window (measured twice, marginal; keep parked).

Not proposed (already shipped or measured as not worth it): persistent mapped buffers (mapped rings, N2/N3), indirect
entity batches (SOD-16), dry sink / native model walk (SOD-17/18), hidden mob skip (PERF-ENT-FARM), GPU occlusion of
sections (SOD-19/vk_gpu_occlusion), dynamic-light section masks (already in `terrain/dynlight.rs`), cached clouds (SOD-20),
off-thread chunk decode / translucent sort / window re-sort (PERF-STREAM/-2), region IO and chunk-packet compression on
workers, GPU entity occlusion (decided: 2-3 frames late, not identical), GPU particle simulation (collisions and Random
draws make it non-identical).

## Items

### C1 - Name the unnamed world time (S, first)
**What.** Ask the user for one F3+R record from build 0.6.33+ facing the farm (same spot as 11-05 12.00), then cut whichever
`w_*` stage holds the 2.4-2.7 ms. **Why.** It is 60 % of the user's frame and steady; nothing else on this list is as big.
**Lossless.** Measurement only. **Measure.** The record's `w_setup .. w_hand` columns; if a stage is still opaque, add laps
inside it (one clock read per lap, as 3c0505c89). Triage hint for the coordinator: if `w_blockent` -> C3, `w_water` -> look at
the double translucent pass (colour + depth of the sorted layer, `game.rs:3266`), `w_prep` -> the 32 Fancy dynamic lights'
gather, `w_update` -> C7.

### C2 - Animated sprite mips made once per strip frame (S)
**What.** `Atlas::sprite_mips(sprite, frame, levels)` is a pure function of the sprite's strip frame and the level count
(the strip frames are fixed images; clock and compass are drawn by the entity / item path, check them). Build every
`(sprite, frame)` chain once (at stitch time, or lazily on first use, dropped on atlas reload / mip-level change) and upload
the stored `MipRegion`s. **Why.** Record 12.10: terrain 0.8-1.16 ms on each tick frame vs 0.07 standing, only with mips on;
a farm's water and lava sprites advance every tick. **Lossless.** Same bytes uploaded at the same point (a test compares the
stored chains with `sprite_mips` for every sprite and frame). Memory: water/lava strips at 16x16 x 32 frames, a few MB at most;
cap per sprite if a texture pack ships huge strips. **Measure.** Flight `terrain` on tick frames with mip 1-4; `anim_mix` look
gate. Files: `crates/client/src/atlas_mip.rs`, `render_world.rs` (`atlas_sprites_changed`), `atlas.rs`.

### C3 - Block entities: verdicts and a section index (M)
**What.** (a) Replace the per-frame `Drawn::fill` (all block entities of all loaded columns, a `get_block` each, twice a
frame: `update_chest_shapes` and `render_all`) and the three `Sig::of` walks over the column map with a per-section list kept
by the chunk insert / remove / block-entity change events (a chunk-map epoch; the PERF-GEN-3 note says the many
`chunks.insert/remove` sites lack one - add it in `ChunkMap`), and visit only sections within the 64-block range. (b) A
`skip_safe` verdict like PERF-ENT-FARM's for block entities whose renderer leaves no state behind (chest, ender chest, sign
without glowing text state, skull...), proven hidden by the same `occlusion::Query`: skipped, not drawn dry. **Why.** A
farm / base has hundreds of chests, hoppers and signs; vanilla draws every block entity within 64 blocks with no frustum
test, and ours runs the whole renderer dry when hidden. Prime suspect of C1. **Lossless.** (a) is a memo of a pure scan
(`MC_LIST_CHECK=1` compares, as PERF-3); (b) uses PERF-ENT-FARM's proof rules and gate (`MC_GFX_DIFF`, 200 random cameras on
occl_chests / farm_rooms, 0 differing frames). Chest lid shapes (`chest_update_shape`) still run for every chest in range:
they are state, not drawing. **Measure.** `w_blockent`; `occl_chests`, a new base scene with 300 chests and signs.
Files: `block_entity_render.rs`, `occlusion.rs`, `mc-core` chunk map.

### C4 - Hanging entities (M)
**What.** Item frames and paintings: (a) make them `skip_safe` where their renderer leaves no GL state (painting: yes by
reading; item frame: only when the held item's renderer is also clean - maps and 3D block items need a check); (b) skip
those whose wall side faces away (the frame lies flat on a full block face: from behind, the block hides it - prove it with
the occlusion query, not with a plane test, to stay exact); (c) a static draw cache: an unchanging frame / painting (same
position, facing, item, rotation, light, dynamic-light raise) replays its recorded command bytes instead of walking the model
and the item. **Why.** 53+ hanging draws a frame in 12.10 (63 % of the drawn lines), drawn at up to 90 blocks. **Lossless.**
(a)/(b) as PERF-ENT-FARM; (c) is a memo keyed by every input the renderer reads (a debug check re-records and compares).
**Measure.** `ent_wet/ent_dry/ent_skip`, `entity_skip_diff.py` with an item-frame wall scene. Files: `entity_render.rs`,
`item_render.rs`, `occlusion.rs`.

### C5 - Cheaper client tick (M)
**What.** (a) Parse every non-chunk packet into its typed form on the connection's reader thread (the chunk packets already
go through `chunk_decode`); the tick only applies them, in the same order, at the same point. (b) `NetEntities.map` is a
`BTreeMap<i32, RemoteEntity>`: keep the id order (the tick walks it) but store entities in a slab with a sorted id vector or
an id -> index table. (c) `NetEntities::tick` allocates `boxes` and `ids` every tick; reuse them. **Why.** Tick frames cost
+2.4 ms; `net_tick` is 0.98 ms with 333 server entities (move / velocity / head / metadata packets per mob per tick).
**Lossless.** Same packets applied in the same order in the same tick; iteration order unchanged (a test runs the old and the
new tables on a recorded packet stream and compares the world state per tick). **Measure.** Flight `ticks`, `net` on tick
frames; `farm_repro.py` (dedicated server on 127.0.0.1). Files: `net_client/conn.rs`, `net_client/entities.rs`, `net_client/mod.rs`.

### C6 - Entity-movement batch packet (M, **user decision**: protocol change)
**What.** A proto2 packet (negotiated like `MCRS|Proto2`, so older own clients keep the v1 packets) that carries one tick's
moves, velocities, head turns and metadata deltas of all tracked entities for a player in one frame, columnar and
varint-coded. **Why.** Those four kinds were 46 728 of the ~54 000 packets in 12.00's session; per-packet framing, dispatch and
lookups dominate `net_tick`, and the server's tracker write path shrinks too. **Lossless.** Game state identical: the client
applies exactly the same values in the same order within the tick (unbatched in the original send order); only the wire
format changes (CLAUDE.md rule 3 allows it; still a protocol decision for the user). **Measure.** Flight `net`; server
instruction counts; packet bytes per tick. Files: `mc-net` proto2, `mc-server/src/tracker.rs`, `client/src/net_client`.

### C7 - Streaming: toroidal window and the chunk-apply rest (M-L)
**What.** (a) Index the render window's slots by `(cx mod W, cz mod W)` so moving it by a column re-binds only the entering
row instead of recycling ~1 050 slots with sink removals and hash work (`sort_chunks`, 1.2-1.6 ms every 16 blocks at RD 32,
PERF-STREAM-2 "left"). (b) `net_apply_chunk` ~1 ms + `chunk_notify` / biome notices ~0.5 ms per arriving chunk: move what
is a pure function of the chunk bytes (height map, section counts, light-gap seeds, the biome-blend notice set) to the decoder
thread, keep the insert and the notices' order on the main thread. **Why.** The user's top priority (fps 800 -> 60 while
running into new terrain); these are the named spikes PERF-STREAM-2 left. **Lossless.** (a) The drawn `SectionDraw` sequence
is checked against the scan every frame in the test build (PERF-1's check); (b) the decoder's results are compared with the
main-thread computation (`chunk_decode_tests`). **Measure.** `load_hitch_bench.py run` (fly 25 s and tp), max / p99 / frames
> 5 ms at RD 16/24/32. Files: `render_world.rs` (window), `mesh_queue.rs`, `net_client/chunks.rs`, `chunk_decode.rs`.

### C8 - Parallel entity prepare (L) - DONE (setting `entity_parallel`, default OFF: the user decided on 2026-11-25 that it stays off, "entity_parallel stays off"; decisions: `docs/decisions/pending/gp3-c8.md`)
**What.** For `skip_safe` kinds (they start from a known GL state and leave none), run each visible entity's verdict and
model walk on a worker pool into a per-entity op buffer (the SOD-18 region-op format), then hand the buffers to the
emulator in the original draw order. **Why.** A visible farm still costs ~1.5 us a mob on main (`hidden_box` 16 %, part walk
34 % per PERF-GEN-3) and 1.1-1.7 ms in the user's records. **Lossless.** The same f32 operations per entity (no FMA, no
reordering inside an entity), the same ops in the same order to the worker; anything that reads shared mutable state
(the enderman's Random, slimes' GL_NORMALIZE, boss bars) stays serial, as `skip_safe` already decides. **Measure.**
`farm_repro.py` open farm, `occl_open` (500 mobs), `n1_mobs`; `MC_GFX_DIFF` on the parallel switch. Files: `entity_render.rs`,
`render-vk/src/entities/walk.rs`, `emu/thread.rs`.
**Result.** Not the model walk alone (the emulator thread already walks the matrices, SOD-18; it was 22 % of a mob's main cost): the whole renderer of a plain
mob (`entity_par::eligible`: `skip_safe` kinds; held items and block helmets are drawn by the frame's thread at a mark) runs on 2 worker threads into the emulator's
queue-entry format (`Emu::side_begin`, `SideRec`), and the frame's thread queues the recordings in the drawing order as they finish (`Emu::side_replay`; texture
binds and the flight record happen at marks). The verdicts stay serial (their proof budget and memo make an answer depend on the order of the questions).
Picture gate `MC_GFX_DIFF=entity_parallel` (`tools/scripts/entity_par_diff.py`, `MC_ENTITY_PAR_WAIT=1`): 5 scenes x 60 random cameras, 3 445 recordings replayed, all
frames byte-identical. PC (Ryzen 9 5950X, RTX 4060 Ti, 1280x720, fancy graphics, `entity_par_bench.py`, scenes `par_near_N`: N mobs within 16 blocks, 5 interleaved
rounds, medians, main thread): entities 50 mobs 0.159 -> 0.103 ms, 150: 0.419 -> 0.251, 360: 0.909 -> 0.564 (-35..-40 %); main cpu 0.386 -> 0.334, 0.690 -> 0.543,
1.203 -> 0.941. The frame time is the emulator thread's in these scenes and did not drop (0.709 -> 0.699, 1.128 -> 1.155, 1.595 -> 1.727 ms: the workers' hyper-threading
siblings cost it ~5 %); a frame that is main-thread bound gains the main-cpu difference. On the contended GCP VM (no spare cores) it is slower (1.7 -> 2.3 ms; a guard
switches the workers off while they wait long).

### C9 - Self-checks on a rotating sample (S, **user decision**)
**What.** RENDER-AUDIT's `judge_handle` over every listed id each pass (15 % of the render thread at RD 32), the section
graph's walk audit every 3rd frame (0.5-1 ms while streaming) and `chunk_audit: Light` (on in 12.00): check a rotating 1/8
slice per frame, so every id / section is still checked within a few frames. **Why.** They are safety nets that cost real
time; the user's 12.00 record had `chunk_audit` Light. **Lossless.** The picture and behaviour do not depend on them; only a
fault is caught a few frames later (that latency is the decision). **Measure.** gen_bench RD 32 render-thread busy.

### C10 - HUD command stream cache (M) - DONE on branch worktree-agent-a3d666a982496b9fe (setting `hud_cache`, default on; decisions: `docs/decisions/pending/hud-cache.md`)
**What.** Record the in-game HUD's emulator stream (hotbar, health / food / armour / air, XP bar, crosshair) with a key of
every input it reads (slots + counts + damage, vitals, XP, the window size, the options, the flicker / regen tick state);
replay the bytes when the key is unchanged, re-record otherwise. Chat and F3 stay live. **Why.** `gui` is 0.19-0.2 ms in
every frame (5 % of the user's frame, more on slow CPUs). **Lossless.** Byte-identical stream by construction; a check mode
re-records and compares each frame. **Measure.** Flight `gui`; HUD look scenes.
**Result.** The cache records the emulator thread's queue entries (not GL calls) of three HUD segments and queues the same words again; HUD scene A/B (1280x720, full survival HUD, 3 rounds interleaved): main-thread `gui` span 0.016-0.017 ms -> 0.003 ms (cpu main 0.196 / 0.192 -> 0.181 / 0.186 ms). The gen_bench flight world has an almost empty HUD (`gui` 0.003 ms either way, RD 12 and 32), so the 0.19 ms of the user records is not the cacheable part: chat, F3, the held-item name, the overlay message and waits stay live. `tools/scripts/hud_cache_check.py` (+ `--script`) is the lossless check; screenshots with the cache off and on are byte-identical.

### S1 - Per-connection writer thread (M)
**What.** SP7 as briefed in `SERVER_PERF.md` 0.4: the CFB8 encryption and socket write per connection on a writer thread;
the tick thread hands over the packet bytes in order. **Why.** `poll_at` 3.8 / 6.0 % at 12 / 32 bots, 19 % at 100 players.
**Lossless.** Same bytes in the same order per connection. **Measure.** `remote.py perf --rev A --rev B --rounds 5`, the 32-bot
soak, tick-thread instruction counts (memory: judge by instructions, wall time swings 30 %).

### S2 - Parallel entity tracker (M-L)
**What.** `entity_map_tick` (8.5-19.7 % of the tick): each tracker entry's update reads its entity and the players and writes
only its own state and outgoing packets. Compute the entries' updates on a pool into per-entry outboxes, then append them to
the players' queues in the original entry order. **Why.** The largest server hotspot left after SP11 in busy / tnt scenes.
**Lossless.** Per-connection packet order identical (test: a recorded busy run, byte-equal network output); `SyncedData`
dirty flags are per entity. Anything that touches shared state (the entity map's removals, `JavaHashMap` iteration) stays
in the serial merge. **Measure.** perfbench busy / tnt / soak instructions; oracle suite.

### C11 - SIMD section cull (S-M)
**What.** The frustum flags over the dense section array with f64x4 (or f32x8 where vanilla's test is float) evaluating the
same plane expressions in the same order. **Why.** `cull` 0.13-0.17 ms every frame. **Lossless.** Same IEEE operations
without contraction (`-C target-feature` must not enable FMA for this code; a test compares flags against the scalar path for
random cameras). **Measure.** Flight `cull`, gen_bench.

### S3 - Ticking-chunk set (M, Opus design)
**What.** SP18: rebuild the ticking-chunk set only when the players' chunks change, replaying `identities.next()` so the
identity-hash order is the same. **Why.** ~4-4.7 % at busy / 32 bots. **Lossless.** Only if the replay keeps every
identity draw (D161); oracle suite is the gate. **Measure.** perfbench, oracle.

### C12 - Particle store without boxes (M)
**What.** `Box<Particle>` in a `VecDeque` -> a typed slab per particle kind (or one enum vector) updated in the same order.
**Why.** Fire fields: ~80 ns a particle, compute-bound (PERF-GEN-3); low in the user's records (7 us), so ranked last.
**Lossless.** Same update order, same Random draws. **Measure.** `part_storm`, the fx bench of PERF-GEN-3.

### S6 - SRV-FARM: stuck mobs (done, branch worktree-agent-a2bc7948ca7a42ddf)
**What.** A cross-tick path search memo keyed on (start, target, box, flags, range, fall) and validated by per-section content
stamps (`Section::content_stamp`), so mobs sealed in rooms stop re-running the same flood. Lossless: the digest of the probe's
packet stream, Random seed and entity counts is equal with the memo on and off in every scene. **Measured** (probe scenes `farm`,
`sealed`, `hall`, `--no-path-memo` for the A/B): sealed hall of 100 mobs 2.23 -> 1.30 ms/tick; a crammed 3x3 with 120 mobs is not
path-bound (push-away 12.5 %, find_path ~1 %); busy scenes unchanged. Details and the "dormant mobs" estimate (SPX, not built):
`docs/decisions/pending/srv-farm.md`.

### S7 - ENT-COLLIDE: entity collision in a crammed cell (done, branch worktree-agent-acb8d2072dd704d1b)
**What.** Checked the "entity scan in every `move`" premise: already skipped (the entity part of the collision query runs only with a
boat or cart in the world and then reads the `BOAT` class index; a far boat costs ~1 % of the farm tick), and the multiplayer client has no
push and no entity lists (client tick of 120 crammed mobs 0.06 ms). The remaining n^2 is the server's crowd push; it is now one fused walk
(`push_away_fused`, one lookup per entry, no vector). **Lossless**: probe `--digest` equal with `--no-push-fused`; fuzz test of fused vs
plain. **Measured** (probe `farm`, interleaved): 120 mobs -1..3 %, 300 mobs 3.08 -> 2.83 ms (-8 %). A capped push for crammed mobs
(SPX, not built) would save ~6 % / ~20 % at 120 / 300 mobs; `entity_working_copy` + swap is ~10 % of a 120-mob tick and the next target.
Details: `docs/decisions/pending/ent-collide.md`.

### S8 - DORMANT-MOBS: dormant mobs + crowd push cap (done, branch worktree-agent-aa170aee4be9d35f0)
**What.** SPX, server rows `dormant-mobs` and `crowd-push-cap`, **default ON** (user 2026-11-06: "make it so this can be on by default"). Crammed zombies /
creepers whose target search the path memo answers the same again (no path, or a path the crowd blocks) skip the target and goal selectors until something
changes (damage, fire, a block / stamp change under the search, a player or the target within 10 blocks, a moved target, a 20-tick re-check); a mob crammed
among >= 8 (24) others pushes every 2nd (4th) tick, 2x (4x) as hard. Single-player stays vanilla (no row). **Measured** (GCP VM, quiet, thread cycles, 3
interleaved rounds, player 14 blocks off): farm (120 mobs, 3x3) 1.59 -> 1.50 ms (-6 %), 55 of 90 eligible asleep at the end, 44 % of their ticks asleep, 60 %
of push scans skipped; sealed +0.3 %, hall +1.7 %, busy 0.0 % (overhead of the extra bookkeeping). With the player 4.5 blocks off only the cap acts: -5.5 %.
Decisions: `docs/decisions/pending/dormant-mobs.md`.

## Decisions for the user
- **S7 cap**: built as S8 (the user chose default ON).
- **C6**: a proto2 entity-movement batch packet (our client and server only; older own clients keep v1).
- **C9**: self-checks (render audit, graph audit, chunk audit) on a rotating sample instead of every frame.
- **S4**: per-region parallel server ticks are not behaviour-identical (entity / block interactions across regions, the
  shared Random): only as an SPX extension, default off, if wanted at all.
- Ask for a **new F3+R record (build >= 0.6.33) facing the farm** to run C1.

## Order of slices
C1 (ask for the record now) -> C2 (S, independent, lands at once) -> C3 or whatever C1 names -> C4 -> C5 -> C7 -> S1 -> C8 ->
C10 / C11 / S2 / S3 / C12 as the profile then says. At most two working agents at a time (pace rule): one client, one server.

## User decision 2026-11-25 (settings audit)

The user answered: "(1) duplicates: keep one each - drop potion_particles and far_block_particles toggles (slider 0 % = off, map an old `off` to 0 %), drop our `clouds` row (vanilla Clouds does it), drop `uncapped_fps` (Max FPS Unlimited + a vsync switch); (2) one "Fade In" switch for both real chunks and LOD pieces, default ON (old configs: either key on -> on); (3) hide `sonar_block` until SN-3 (FileOnly); (4) keep today's defaults (vk_gpu_pose on, lod_plants on, modern_stats_screen on; entity_parallel stays off) and fix the design docs to match."

For this roadmap: `uncapped_fps` ("Uncapped FPS") is off every screen (Max FPS "Unlimited" plus the vanilla Use VSync option do its job; `--uncapped-fps` and `MC_UNCAPPED_FPS` stay for perf tests; migration 2 turns an old `on` into `fps_limit=unlimited`, an explicit cap wins). `potion_particles` and `far_block_particles` are off every screen (the Particles sliders do it; an old `off` becomes `particle_amount_potion=0` / `particle_amount_block_break=0`). `clouds` is off every screen (vanilla's Clouds option decides; an old `off` is dropped). `entity_parallel` stays default off until EMU-WET and ENT-BAKE are confirmed landed.
