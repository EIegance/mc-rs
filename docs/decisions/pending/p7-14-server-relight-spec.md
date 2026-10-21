# P7-14 spec: server relight extension `server-relight` (Opus, 2026-10-21)

User decision 2026-10-21 (`server-relight-extension.md`): vanilla's stale light is fixed **on the server**, toggled in
server.properties (server manager, Extensions tab), **default off**; the corrected light is sent to every client, so vanilla
1.6.4 clients benefit. Slab shading (VK-S) stays client-side. This **supersedes QUEUE row SL** (no mod runtime needed: a core
flag like `monster-spawn-max-light` / `extended-view-distance`) and takes the "Phosphor correctness fixes" bullet out of SPX.
Phosphor's *lazy / batched* lighting stays out: vanilla's inline BFS keeps running at the vanilla moment.

## 1. What vanilla leaves stale (evidence: `oracle_lightorigin`, `vk-l-relight.md`; the port has the same cells)
| # | Case | Vanilla cause | Repro |
|---|---|---|---|
| S1 | Dark lava / cave air, mushrooms, generated torches (16293 block-dark cells at spawn, t200) | generator writes sections directly; population `setBlock` skips `updateLight` when `isAreaLoaded(17)` fails; `checkBorderLight` repairs 8 of 4096 steps a tick per chunk (slow) | seed 3 default, spawn, look at cave lava lakes; probe `worldlightorigin` t200 |
| S2 | Sky seams / bright patches along new terrain (37 dark / 181 bright stored) | `lightGaps` / `updateSkyLight` skip unless `isAreaLoaded(16)`; `recheckGap` flags lost when skipped | same probe, tick 320 after the 240-block flight east |
| S3 | **Received** light wrong although the server's is right (sky 20658 dark / 18661 bright, block 28566 dark at t320) | chunk sent before a neighbour's population relit it; light writes never mark `ChunkHolder` dirty (`ServerWorldEventListener.notifyLightChanged` is empty); a block packet carries no light and the client's own `updateLight` bails within 17 of its view edge | fly east on seed 3 with a vanilla client; dark diagonal shadows at chunk edges |
| S4 | Leftovers after big edits | `updateLight`: decrease cut at Manhattan `< 17`, 32768-entry queue | probe: remove a 40x40 stone roof (11 cells stay wrong after a vanilla `updateLight` at each wrong cell, lightorigin t320) |
| S5 | Old saves | stale light stored in region files by vanilla | load any vanilla world |
Not fixed (non-light state): stale **height maps** (7 columns at t50, grass at 63 vs 64). The fix uses the stored height map
(`hasSkyAccess`), so `canSeeSky`, rain, snow and burning keep vanilla's heights. A later toggle may fix heights.

## 2. Algorithm: vanilla engine untouched + a bounded post-pass corrector (Starlight queues, `mc_core::relight`)
- **Target** = the unique fixed point of `findLight` over the loaded chunks with stored heights (`relight.rs` module doc).
  A chunk whose 3x3 is loaded has a fully determined target (light travels <= 15 blocks).
- **Key lemma (gives a cheap filter):** a region where every cell satisfies `light == findLight(cell)` IS the target (any
  value above its source has a strictly brighter neighbour; the chain ends at a source). So a clean chunk costs one scan.
- **Suspect queue** (World field, insertion-ordered `Vec<(cx,cz)>` + `ChunkMap<()>` dedup; no HashMap iteration). Pushed
  only while the option is on, by: T1 chunk generated; T2 `populate_chunk_at(cx,cz)` -> the 2x2 it writes (cx..cx+1, cz..cz+1);
  T3 chunk loaded from disk; T4 every vanilla bail-out: `update_light` skipped by `is_area_loaded(17)`, its `< 17` cut taken
  at a level > 0, its queue reaching 32768, `chunk_update_sky_light` / `lightGaps` skipped by `is_area_loaded(16)` -> the
  chunk of (x, z); T5 a corrector write into a missing section (below).
- **Per chunk** (only when its 3x3 is loaded; else it stays queued, order kept): (a) scan all cells of existing sections with
  `relight::find` over a `LightGrid` adapter on `World` (reads nibbles, `height` = stored height map, `id` = None outside
  loaded chunks); (b) clean -> done; (c) else re-seed: `push_decrease` every cell of the chunk at its current value, push the
  sources, `Relighter::run` (spills into loaded neighbours both ways, never into unloaded columns). Sky only with
  `has_sky_light` (overworld); block light everywhere.
- **Missing sections:** a write of a non-zero value into a `None` section goes through vanilla's `World::set_light` (creates
  the section, re-runs `populate_height_map` - vanilla's own side effect at that moment), then T5 re-queues the chunk (the
  height-map pass wipes horizontal sky light). Writes into existing sections are direct nibble writes + chunk modified flag.
- **Budget** (deterministic, never wall time): per tick per dimension at most 8 scans and 2 re-seeds; the rest waits.
  Exploring at 10 m/s needs ~0.7 chunk/tick; a fresh 441-chunk spawn drains in ~55 ticks of scans.

## 3. Where it hooks in the tick
`World::tick_server` (world/tick.rs): after `tick_chunks()` (block ticks, `checkBorderLight`, `lightGaps`), **immediately
before** `chunk_map_tick` -> `relight_ext::drain(budget)`. Population / generation done later in the tick (player chunk
loading, entity tick) is picked up next tick. Off: one `if self.server_relight` per hook site, no queue, no allocation.

## 4. Getting the corrected light to clients (vanilla packets only)
- Per chunk `light_dirty: u16` section mask + `light_written: tick` in World, set by **every** server light write while on
  (`set_light`, direct nibble writes, `populate_height_map` sky fill) - covers S3 whatever the cause.
- New pass at the end of `chunk_map_tick_impl`, **after** vanilla's `holder_send_changes` loop, over holders in `chunks`
  (creation) order with a persistent round-robin cursor: resend a holder when `mask != 0`, `now - light_written >= 10`
  (settled), and its last light resend is >= 20 ticks old. Packet: **Packet51 non-full** (`data::chunk_packet(world, cx,
  cz, false, mask)`; the perf-layer deferred path too) via `holder_send` (skips players with the chunk pending: their full
  chunk will carry the light). Use the mask the writer returns (null sections drop out); never send mask 0. Clear the bits.
- Global budget: at most 8 light resends per tick per dimension (~4 KB each compressed; worst ~32 KB/tick).
- Clear bits too when a holder's 64-change Packet51 or a full Packet51/56 to all its players carries those sections.
- Vanilla client effects of a non-full 51 (ClientNetworkHandler.handleWorldChunk, all vanilla behaviour): `clearBlockResets`
  for the chunk, `update()` replaces blocks + both light layers of the masked sections and keeps the others,
  `populateHeightMapOnly`, re-render of the whole chunk, `resetBorderLightChecks`. The packet carries the server's blocks,
  so a cleared reset still ends correct. Sky light is not time-dependent in 1.6.4 (subtracted at read): no churn.

## 5. Option and constraints
- Key `server-relight` (bool, default `false`): `settings.rs` (`p.contains(..) && get_bool`, notice when true: "an
  extension: the server relights stale light and resends it; changes mob spawning / grass / snow where light was wrong"),
  `server-manager/src/props.rs` `ext(..)` row, host cfg -> `Server::set_server_relight` -> `World.server_relight` on all
  dimensions (pattern of `set_monster_spawn_max_light`). Not written to the file unless present (as the other extensions).
- **Off = byte-identical vanilla**: no extra work, no packets, no queue; the full verify suite and SP bench unchanged.
- **On changes only light**: the corrector draws no Random, changes no block, meta, entity, tick list, height map (except
  vanilla's own section-creation path above) and sends only extra Packet51s. Everything that *reads* light (spawning,
  grass / mycelium, ice / snow, crops, saplings, zombie burning, cave sounds) follows the corrected values: intended.
- Deterministic: FIFO queues, fixed budgets, no threads, no time budgets. Corrected light is saved (vanilla format).

## 6. Test plan (oracle-free, plus the vanilla client)
1. Invariant (mc-core, `tests/server_relight.rs`): seed-3 spawn area through the real generator, option on, drain; every
   chunk with a loaded 3x3 equals `Dense::relight_all` of its 3x3 blocks with the stored heights. Same after 500 random
   block changes interleaved with the vanilla engine and partial drains. Scan says clean <=> equal (lemma check).
2. Only light: snapshot World (blocks, meta, heights, sections, entities, pending ticks, `rand` state) before / after a drain:
   only light nibbles (and vanilla-path sections) differ.
3. Off: whole suite as today; a counter test proves no hook ran and no extra packet left.
4. lightorigin on: rerun the `worldlightorigin` port run with the option on: stored wrong cells 0 in chunks with a loaded 3x3
   once the queue is empty; received light (replay the sent 51/56s into a client-side chunk model) wrong cells 0 >= 40 ticks
   after settle. Budget test: <= 8 resends / tick, <= 1 per chunk / 20 ticks.
5. Vanilla client: the original 1.6.4 client (oracle client probe if it can target our server, else a manual playtest)
   connects to the Rust server with `server-relight=true`, flies the lightorigin path: no disconnect / exception; its light
   dump equals the server's in settled chunks. Plus our Rust client on the same run.
6. Perf: SP bench explore + crowd, on vs off (target: scan <= 0.3 ms / clean chunk, re-seed <= 3 ms); mutants on `relight_ext`.

## 7. Slices (Sonnet porters)
| Slice | Size | Content |
|---|---|---|
| SRL-1 | S | option plumbing (settings, props.rs ext row, host / Server / World flag, tests like monster-spawn-max-light) |
| SRL-2 | M | `mc-core/src/world/relight_ext.rs`: `LightGrid` adapter on World, suspect queue + T1-T5, scan, re-seed, budget; tests 1-2 |
| SRL-3 | M | light-dirty masks, chunk-map resend pass (+ perf-layer path), budgets, bit clearing; tests 3-4 |
| SRL-4 | S-M | vanilla + Rust client compatibility (test 5), perf numbers (6), docs: SERVER_PERF section 3, QUEUE (SL superseded) |
| SRL-5 | S | optional: singleplayer (integrated server) toggle as a launcher / world option |

## 8. The client relight (VK-L) and P7-13
- Keep `mc_core::relight` (the server extension reuses it). Keep `client_light.rs` and the `client_relight` key working as
  a fallback for vanilla servers, but **remove its launcher / options checkbox in SRL-4** (power users keep the key in the
  options file; documented gaps: block updates P7-13, edge dimming). Retire the code entirely if nobody asks after 1.0.
- **P7-13: skip now** (close as superseded by P7-14). The server fix covers Rust servers and singleplayer (SRL-5); fixing
  the overlay's block-update gap (S-M) only helps on vanilla servers with a hidden option. Reopen if a user asks.
