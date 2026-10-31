# Horizon deep dive: how it loads and draws many chunks fast, and what we can take

Research only (2026-10-31). Source: `github.com/horizon-rust/horizon`, `main` at `b8f8c2515df7` (2026-10-31), shallow
clone read in `U:/mcwt/research/horizon/src` (nothing built or run). Paths below: `R/` = `crates/horizon-client-render/src/`,
`L/` = `crates/horizon-client/src/`, `P/` = `crates/horizon-protocol/src/`. Our paths are repo-relative.

## 0. One-screen summary

- **What it is.** A Rust rewrite of Minecraft Java "26.3" (protocol 777), ~800 k lines of Rust (client crate 400 k, world
  173 k, renderer 112 k). Renderer: **wgpu 30** (Vulkan / DX12 / Metal / GL). It uses no ECS and no async runtime in the game.
  `struct Game` (~290 fields) is split over ~180 `impl` files. Plain `std::thread`s, `Mutex` + `Condvar` queues, mimalloc.
- **License: MIT** (`LICENSE`, "Ludovic Marie and the Horizon contributors"). Copying code is allowed **if** the copyright and
  license notice go with it. Some parts carry their own licenses (`THIRD_PARTY_NOTICES.md`: a patched wgpu-hal, AMD FSR shader
  ports, fonts, icons). **No code was copied.** This report takes ideas only. If we ever lift code, flag it and add the MIT
  notice.
- **Why chunks arrive fast.** The modern protocol's **client-paced chunk batches**. The server sends `ChunkBatchStart`, N
  columns, then `ChunkBatchFinished`. The client answers `ChunkBatchReceived(chunks_per_tick)`. Horizon's client always asks
  for **64 per tick**, vanilla's ceiling (`L/game/remote.rs:2672`). Up to 10 batches may be unacknowledged. A column is encoded
  once for all players, its sections are cached by identity, and large frames are compressed once and shared between
  connections (`L/lan/chunks.rs`, `L/lan/conn.rs:1321`).
- **Why it meshes fast.** One worker pool (cores - 1) with **one priority heap** for every job: generate, decorate, finish,
  light, mesh, save, free. The priority is the squared distance x 4 + a bias, and the heap is **re-ranked when the centre
  moves**. Submission is bounded: at most workers x 32 mesh jobs and workers x 4 light jobs in flight. A section is meshed
  only once its 3 x 3 columns are all present and lit, so it is meshed once. Jobs carry **`Arc` snapshots** of the 3 x 3
  columns (copy-on-write sections), so making a job copies nothing. The frame never meshes. It only **uploads, nearest
  first, for 2 ms** (`R/streaming.rs`, `L/game.rs:14425`).
- **Why it draws fast.** One vertex arena with first-fit ranges and 256 MiB pages. One indirect multi-draw per page and
  distance band. Quads are bucketed by facing, in an order that makes the visible buckets 1-2 contiguous runs. A 24-byte
  vertex. Off-thread cave culling over dense arrays. Two-phase **GPU occlusion by rasterising section boxes** against
  phase-1 depth (no Hi-Z pyramid). It switches itself off when it hides less than 10 %.
- **Most of their own big FPS gain was not rendering.** The headline (RD16 village 8 -> 1041 fps, `docs/graphics.md`) came
  from three things: not ticking mobs outside the simulation distance, a background region writer, and the arena + multi-draw.
- **For us (we already have most of the draw side: arenas, facing buckets, GPU cull compute, exact section graph).** The
  top takeaways:
  1. client-acknowledged chunk batches instead of a fixed `chunk_send_rate`;
  2. cheap mesh-ahead validation (revision counters or `Arc` identity instead of comparing ~280 KB per pick);
  3. a fully asynchronous mesh mode, upload-only frames (an option beside `fill_order`);
  4. mimalloc;
  5. a faster path for the integrated memory pipe (no deflate / inflate of chunk data);
  6. Horizon's facing-bucket order;
  7. later, the "far ring" (saved chunks past the server view, never ticked) for SRV-RD.

## 1. Architecture

| aspect | Horizon | file |
|---|---|---|
| Crates | 31 workspace crates: `horizon-client` (game, server, LAN host, bin), `horizon-client-render` (world data, mesher, light, streaming, `gfx`), `horizon-world` (NBT, regions, worldgen, block behaviour), `horizon-core` (Random, paletted storage, noise), `horizon-protocol` (protocol 777 codecs, framing, zlib, encryption), `horizon-threads` (priorities, allocator) | `Cargo.toml`, `AGENTS.md` |
| ECS | None. `struct Game` with per-feature `impl Game` blocks in `game/<feature>.rs` | `AGENTS.md` |
| Async | None in the game. `tokio` only in telemetry-server and mod-registry | `crates/*/Cargo.toml` |
| Single player | The default since their #1514: a second `Game` ("serving") on a **Server thread**. The window joins it as a client over an in-memory connection, exactly like a LAN guest (`remote`). The old in-frame path is deprecated | `L/game/integrated.rs`, `AGENTS.md` "The two single-player paths" |
| Server | The same game code headless (`--dedicated`). `horizon-server` is only a supervisor | `crates/horizon-server` |
| Client threads | main/render (winit) + network reader + **chunk decoder thread** + streaming worker pool (cores - 1; battery mode halves it) + occlusion-graph worker + LOD sampler pool (up to 6) | `R/graphics.rs:601`, `L/game/remote_chunks.rs:1`, `R/gfx/occlusion.rs:9` |
| Server threads | tick thread + the same streaming pool (generate / decorate / light / save; `mesh = false`) + **encode warm-up pool** (one per core) + per-connection reader + **writer thread** (frames, compresses, encrypts, sends keep-alives) + far-ring readers + background region writer | `R/streaming.rs:1490`, `L/lan/chunks.rs:364`, `L/lan/conn.rs:1` |
| Priorities | Render and server threads `THREAD_PRIORITY_ABOVE_NORMAL` (Windows) / QoS user-interactive (macOS) above 4 cores. Workers normal | `crates/horizon-threads/src/lib.rs` `favour_current` |
| Allocator | mimalloc as the global allocator. When every worker has been idle for 5 s it hands freed pages back to the OS | `horizon-threads/src/lib.rs:198`, `R/streaming.rs:600` |

## 2. Server chunk pipeline (generate / load -> send)

1. **Load or generate on workers.** `Job::Generate(x, z)` first tries `generator.load` (the region file). If the chunk is
   not saved, it makes a proto chunk. `Job::Decorate` takes a 3 x 3 of protos by value, in vanilla's decoration order
   (`DecorationOrder`; order-dependent writes). `Job::Finish` makes the final chunk. All of it runs in one heap, nearest
   first, with at most workers x 2 decorations in flight (`R/streaming.rs:178`, `:1320-1420`).
2. **Light on workers** once the 3 x 3 is present: `Job::Light` carries a `Box<Region>` of `Arc<Chunk>`. Results come back
   with a sequence number and stale ones are dropped. Edits made after the snapshot are replayed (`light_log`) (`:1440-1475`).
3. **Saving off-thread.** `Job::Save` goes ahead of all other jobs (priority `i64::MIN`). Unloaded chunks are written by a
   background region writer. A load sees queued records first (`docs/graphics.md` "What changed").
4. **Choosing what to send** (`L/lan/hub.rs:1625 update_chunks`, `:1755 next_batch`). This is vanilla
   `PlayerChunkSender.sendNextChunks`:
   - `batch_quota = min(quota + chunks_per_tick, max(chunks_per_tick, 1))`;
   - nothing is sent while `unacknowledged >= max_unacknowledged`. That limit is 1 until the first ack, then 10
     (`hub.rs:2687`);
   - the near queue is closest first (`requeue` on a view change). A column is "ready" when it is lit and its 3 x 3
     neighbours exist (so its light layers are complete).
   - What is left of the quota goes to the **far ring** (below).
5. **Encoding once.**
   - A column taken by several players' batches is encoded once (`Columns::add`, a use count; the last user takes the
     bytes, the others clone).
   - Each section's wire bytes and light DataLayers are **cached by section identity**. Sections are immutable behind
     `Arc`. An edit goes through `Arc::make_mut` and so moves the section, and a kept `Weak` stops the old address being
     reused. "Same address = unchanged section" (`L/lan/chunks.rs:180 Encoded`). Heightmaps are cached per column too.
   - The new sections of a batch are encoded in parallel on the **warm pool**. The tick thread works too and never waits
     (`warm`, `:711`). Below 16 uncached sections it stays inline (`WARM_MIN`).
   - Uniform light sections are left out ("when not uniform", `:190`).
6. **Compression.**
   - Done on the per-connection writer thread with `flate2` on the **zlib-rs** backend (pure Rust, SIMD) at the default
     level.
   - Bodies of 8 KiB or more are compressed **once for all connections**. `SharedFrames` is keyed by length + two 64-bit
     hashes, with a 32 MiB LRU (`L/lan/conn.rs:1321-1395`).
   - Memory connections (the integrated server) are **not compressed** (`conn.rs:778`).
7. **Far ring** (`L/lan/far.rs`, off by default). Past the server's view distance, up to `max_view_distance`, a player is
   sent the chunks **the save already has**:
   - they are read on threads of their own, sent, and dropped. They are never loaded, generated or ticked;
   - bodies are kept a while for players who walk back;
   - a **brake** pulls the ring in while ticks run long and lets it out slowly afterwards.
8. **Simulation distance.** Entities outside the entity-ticking range only check despawning. Their notes say this was the
   biggest win at RD 32: the RD 32 baseline ticked 7x as many mobs as vanilla.

## 3. Client pipeline (receive -> decode -> light -> mesh -> upload -> draw)

- **Receive / decode.**
  - `LevelChunkWithLight` packets go to a **decoder thread** as soon as the network thread hands them over. It turns them
    into a client `Chunk` (`L/game/remote_chunks.rs:1-4`, `submit` `:229`).
  - The frame inserts decoded columns in packet order with a budget of **1 ms a frame** (`CHUNK_PACKETS_PER_FRAME`).
    Events that have waited 50 ms (`BACKLOG_LIMIT`) are all handled at once (`L/game/remote.rs:1390-1450`, `:492`).
- **Ack.** On `ChunkBatchFinished` the client immediately answers 64 chunks per tick, the vanilla calculator's ceiling. The
  comment says it needs no estimate because "meshing runs on workers" (`remote.rs:2672`).
- **Light.**
  - A remote column comes with the server's light: `insert_remote` marks it lit, no client light job (`R/streaming.rs:797`).
  - `LightUpdate` marks the changed sections and their 26 neighbours dirty (`light_updated`).
  - Local generation is lit on workers (section 4).
- **Mesh scheduling** (`R/streaming.rs:1475-1555`).
  - Dirty sections are kept per column. A column is a candidate only if **all 3 x 3 columns are lit and none is being
    relit**, so a column is not remeshed for each neighbour's arrival.
  - Candidates are selected **nearest first by O(n) `select_nth_unstable`**, up to workers x 32 minus the jobs in flight.
    What is not taken stays dirty and is chosen again next frame from the current centre (`nearest_first`, `:2179`; their
    issue #3629: unbounded queues went stale).
  - The priority is the squared distance x 4 + bias: bias 2 for a column's first mesh, 0 for a remesh, so **edits beat new
    terrain**.
  - The whole heap is re-ranked when the centre / loading screen / extra areas change (`requeue`, `rank_again`).
  - **No frustum or view-direction priority**: pure distance.
- **Mesher** (`R/mesher.rs`).
  - Per section, vanilla block models and neighbour culling: **no greedy meshing** for near terrain.
  - The section is unpacked once into a padded 20^3 array of blocks and light (`Padded::fill`). The visibility graph uses a
    stack bitmap with early exits (10x faster on open sections, `docs/visibility-benchmark.md`).
  - The 24-byte `TerrainVertex`: f32 position, fixed-point UV, texture-array layer, RGBA, packed light.
  - Solid quads are bucketed by facing on the worker (`sort_solid` -> `mesher/sides.rs`), and a tight vertex AABB is stored
    for culling.
  - Per-worker scratch (~88 KiB). Mesh buffers are recycled through a pool (16 MiB / 128 meshes).
  - Meshes the renderer has copied are **freed on a worker** (`Job::Free`). Freeing them in the frame cost up to 20 ms at
    RD 32.
- **Results to the frame.**
  - A `Mailbox` (`Mutex<VecDeque>`) that the frame only `try_lock`s: "never waits for a worker half-way through a send".
    `mpsc` was dropped for this; it caused 10-30 ms 1 % lows (`R/streaming.rs:270-310`).
- **Upload** (`L/game.rs:14425-14490`).
  - Up to 8 meshes in a frame go straight up. Above that they queue, sorted **nearest first**, and upload until
    **2 ms** of the frame are spent (at least one).
  - Optional player budgets: a count a frame and KiB a frame (`chunkUpdates`, `uploadBudgetKiB`; off by default).
  - A newer mesh of a waiting section replaces the old one, and meshes of unloaded columns are dropped.
  - GPU side: one vertex **arena** with first-fit free lists in 256-vertex grains and pages of at most 256 MiB, which spill
    to system memory when VRAM is full (`R/gfx/arena.rs`).
  - Copies are recorded into one "Section uploads" encoder. Per-frame data goes through a reused **staging belt**, because
    `write_buffer` makes a staging buffer per call (`R/gfx/upload.rs`).
- **Draw.**
  - Resident sections are stored densely, grouped by column. A column box outside the frustum or past the distance rejects
    all of its sections in one test (`R/gfx/resident.rs`).
  - **Cave culling**: vanilla's `SectionOcclusionGraph` BFS, run **on a worker** over dense arrays. Frames use the last
    finished graph, and a newly meshed section is propagated into it at once (`R/gfx/occlusion.rs`).
  - Facing buckets per section in the order `+X, +Z, other, +Y, -Z, -X, -Y`, chosen so that the visible ones are usually 1
    or 2 runs, i.e. 1-2 draws (`R/mesher/sides.rs:21`).
  - One indirect multi-draw per arena page **per distance band**, which keeps front-to-back order within a band. Their
    reason: Mesa on Intel unrolls an MDI with fewer than 4 entries on the CPU (`R/gfx/page_runs.rs`).
- **GPU occlusion** (`R/gfx/cull.rs`, `cull.wgsl`).
  - Phase 1 draws the sections the last readback saw.
  - Then, in the same pass, the box of every other section, grown by one block, is drawn front faces only, with
    `@early_depth_test(force)` and no colour or depth writes. A passing fragment stamps that section's result. Phase 1
    sections are also retested every 8 frames.
  - Phase 2 draws the sections that were seen. Their instance count is written by the GPU, so the CPU never waits.
  - It is exact (pixel-identical): a box that fails everywhere means every fragment of the section would fail.
  - Controls:
    - boxes over 25 % of the screen count as seen;
    - readback is 3 frames late;
    - culling turns itself off while it hides less than 10 % of the solid indices, probing one frame in 64;
    - on Metal it needs at least 1600 sections in view.
  - Their measurement: about half the solid vertices are hidden from the ground at RD 16, more at RD 32.
- **LOD** (`R/lod.rs`, `R/gfx/lod.rs`, `docs/graphics.md` "Distant terrain").
  - Voxel-column tiles in up to 22 levels; from level 6 up, a tile is a heightmap. Faces are merged (greedy) with
    block-scale texture repeats.
  - Tiles come from real chunks (reduced once and cached per scale) or are **sampled directly from the world generator's
    density and surface rules** on a pool. Off by default; it does not work on remote servers (no seed).
  - Shares the terrain arena and passes.

## 4. Lighting

- **Where.**
  - Server: workers, per column, over the 3 x 3 region.
  - Client: none for remote worlds (the server's light is trusted); workers for local generation.
- **How.** A flood fill to the fixed point over the 48 x 48 region, using modern `LightEngine` rules (directional occlusion
  for slabs and stairs; sky sources down to the first occluded edge). Light reaches at most 15 blocks, so the region
  determines the centre exactly (`R/light.rs:1-16`).
- **Incremental.** Edits use `relight_block` (vanilla's decrease / increase passes) directly on resident chunks. A relight
  with a stale snapshot replays the edits made since (`light_log`, `replay_light_edits`).
- **Results.**
  - Only `Vec<Light>` comes back, moved into the current sections with `Arc::make_mut`.
  - A relit chunk remeshes only the sections whose light changed (their #270).
  - Result handling sped up 1.2-1.4x (`docs/performance/lighting-worker-results.md`).

## 5. Memory layout

- **Section**: `PalettedContainer` for blocks (single value / list / global palette, bit-packed longs) and for biomes (4^3
  cells), plus `Light = Uniform(u8) | Full(Box<[u8; 4096]>)`, with sky and block light packed into one byte
  (`R/chunk.rs:290-317`).
- **Chunk**: `sections: Vec<Arc<Section>>` (copy-on-write) and lazy heightmaps (`OnceLock<Box<[i16; 256]>>`, dropped by a
  write that can move the surface) (`R/chunk.rs:377`).
- **Hot-path tuning** (`docs/performance/paletted-container-access-results.md`):
  - palette dispatch hoisted out of the per-cell loops in `unpack`;
  - one map probe per `set`;
  - unchecked packed reads and writes behind a validated index.
- **Caches**:
  - FxHash maps everywhere for chunk and section keys (`R/fast_hash.rs`);
  - the per-section wire cache, the heightmap cache and the shared compressed frames (section 2);
  - the mesh buffer pool;
  - a column cache for the cave graph.

## 6. Other things that make it fast

- **Bounded work queues** everywhere (mesh, light, decorate), re-chosen each frame from the current centre: no stale backlog
  at RD 32.
- **The sweep of out-of-range columns** runs only when the view moves, or every 8th tick otherwise (`scan_age`).
- **Mesh readiness** is checked once per column per frame, not per dirty section.
- **Battery mode**: a 60 / 30 fps cap and half the workers.
- **Telemetry spans** (`HORIZON_SPIKES=MS`) print every slow frame's spans with thread CPU time. This found the
  mpsc / free / allocator stalls above.
- **What they do not have**: SIMD meshing, greedy near meshing, mesh shaders, compute-built meshes. The speed is
  scheduling + batching + culling, not exotic GPU work.

## 7. Side by side with our game

| area | Horizon | ours |
|---|---|---|
| Chunk send pacing | Client acks; quota = client's `chunks_per_tick` (asks 64); up to 10 unacked batches | Fixed `chunk_send_rate` (default 12, 5-40; vanilla 5) in `server_player_tick` (`crates/mc-server/src/lib.rs:1052`); no feedback from the client |
| Chunk packet | One column per packet (paletted, light omitted when uniform); compressed by the connection's writer, shared across players | Vanilla `MapChunkBulk` (56): N columns in one zlib blob (Java `Deflater(-1)` level 6, system zlib for byte identity); deflated on a worker with perf-layer (`mc-server/src/deferred.rs`) |
| Integrated SP | Second `Game` on a server thread; memory connection, no compression | Integrated server thread + memory pipe (`client/src/net_client/conn.rs` `Transport::Memory`); the bulk packet is still deflated and inflated |
| Client decode | Decoder thread; 1 ms/frame insertion budget, 50 ms backlog cap | Inflate at packet parse (`mc-net/src/packets.rs:935`); column built in `net_client/chunks.rs apply_chunks` on the main thread |
| Mesh scheduling | Async pool; heap by distance; bounded in flight; frame only uploads (2 ms) | Vanilla `compileChunks` order kept (`mesh_queue.rs` `take_next`, `DirtyChunkSorter` visible-first). Perf-layer: mesh-ahead guesses on workers, used if `MeshInput::matches` proves them equal (`mesh_ahead.rs:199`), else inline. Fill gate + `fill_budget` 6 ms while filling (`client/src/game.rs:90`, `:1793`) |
| Snapshot for workers | `Arc<Chunk>` / `Arc<Section>` clones, CoW | Copies of 9 columns (`ColumnCache` snapshots, ~150 KB each); validation compares heightmaps, biomes and 27 sections (~280 KB) per pick |
| Neighbour gate | Mesh only when 3 x 3 lit: about 1 compile/section | Ring rule in the fill gate: 1.00-1.14 compiles/section (`chunk-load-speed.md`) |
| Upload | Nearest first, 2 ms auto budget; meshes freed on workers | Upload in the pick's order inside `compile_dirty`; render-vk staging ring, one batch per frame (`render-vk/src/terrain/renderer.rs`) |
| GPU buffers | One arena (pages of 256 MiB), MDI per page and band | Region arenas (8 x 8 x 16), `vkCmdDrawIndexedIndirectCount` per region (`terrain/gpucull.rs`) |
| Facing buckets | 7, order `+X +Z other +Y -Z -X -Y` (1-2 runs) | 13 (cut-out 7 + solid 6), order `+X +Y +Z -X -Y -Z other` (`terrain/vertex.rs:34`); runs merged (`draw.rs:88`) but this order often gives 2-3 runs |
| Frustum | Column boxes, then sections; tight vertex AABB | Region octree (`terrain/octree.rs`), GPU compute (`gpucull.rs`), region cull on the CPU (`client/src/region_cull.rs`) |
| Occlusion | Vanilla cave BFS off-thread + GPU two-phase box raster | Exact CPU section graph (`client/src/section_graph.rs`, SOD-6); C1 entity occlusion (`occlusion.rs`); M2 Hi-Z planned (`CLIENT_PERF_VULKAN.md` 6.1b) |
| Vertex | 24 B | 28 B (`terrain/vertex.rs`) |
| Allocator | mimalloc | System allocator (`client/src/main.rs:4787` only for count features); the server showed allocator 13-17 % of `back` / `busy` (`docs/PERF.md` 2) |
| Worker threads | cores - 1, normal priority; render/server raised | `MC_PERF_WORKERS` = half the logical CPUs (1-8); mesh workers below normal (`mesh_ahead.rs:227`) |
| LOD / far | Far ring (saved chunks) + generator-sampled LOD tiles | None yet; `max-lod-render-distance` parsed only (SRV-RD) |

## 8. What we can take (ranked)

Gains are estimates from their notes and our own measurements (`chunk-load-speed.md`, `PERF.md`). Each one needs an A/B
before anyone claims it. All are extensions behind a setting unless the gain is byte-identical.

| # | idea | expected gain for us | effort | risk to vanilla parity | setting | our files |
|---|---|---|---|---|---|---|
| 1 | **Client-acknowledged chunk batches.** New versioned packets (batch start / finished / received with `chunks_per_tick`). The server sends the client's quota, with at most K batches unacknowledged. The client computes the rate **from its own backlog**, unlike Horizon's constant 64: the number of columns it can insert + mesh in a tick, e.g. from the mesh queue's length and the measured rate. A new `chunk_send_rate` value **Auto** | View 12 fill bounded by the client, not the server: today 2.9 s at 12/tick, 1.6 s at 24; at Auto a fast PC could ask 30-64/tick (~0.5-1 s); a weak laptop asks less and stops getting overrun, so its frames stay smooth. Multiplayer: a slow link self-throttles | M | None with the setting off: the vanilla path keeps 5/tick and bulk packets | y (`chunk_send_rate` = Auto; COMPAT bump) | `mc-server/src/lib.rs` (`server_player_tick` pending loop), `mc-server/src/deferred.rs`, `mc-net/src/packets.rs`, `client/src/net_client/*`, `client/src/game.rs`, `mc-settings/src/registry.rs` |
| 2 | **Cheap mesh-ahead validation.** Replace `MeshInput::matches`' byte comparison (heightmaps, biomes, 27 sections x ~10 KB) with per-section and per-column **revision counters**, bumped on every write. Or adopt Horizon's `Arc<Section>` copy-on-write and compare `Arc::ptr_eq` | The fill budget allows ~50-60 picks/frame at ~0.1 ms each; an estimated 15-30 % of that is the compare + copy. Expect +20-30 % sections a frame during fills (measure). With `Arc`, the 150 KB column copies go too | S (counters) / L (`Arc` through `mc-core::Chunk`: `Box<Section>` and pub `Vec` fields) | None if exact: every write path must bump. Our `Section` fields are `pub`, so a raw write could skip the bump. Keep the byte compare as a debug cross-check, `MC_PERF_JITTER`-style | n (identical output: default on with perf-layer) | `client/src/mesh_ahead.rs`, `mc-core/src/chunk.rs`, `client/src/client_light.rs` (`window_matches`) |
| 3 | **Async mesh mode.** An option beside `fill_order` ("Fastest" today only removes the gate). Workers take every dirty section from one heap: priority = distance (+ a visible-first bias to keep our nicer fill), remeshes before first meshes, at most workers x 32 in flight, re-ranked when the camera crosses a chunk. The frame only uploads, nearest first, under a time budget (2 ms). Block edits within 16 blocks stay synchronous (vanilla's `compileChunks` rule) | Load speed stops depending on fps. A 30 fps iGPU fills at worker speed (several thousand sections/s) instead of ~1.8 k/s; the frame cost of a fill drops from 6 ms to ~1-2 ms of upload | L | The picture during a fill differs (order and timing), the same once filled; vanilla's order stays the default. Needs the edit-latency rule so placing a block never shows a one-frame gap | y (`fill_order` = Async) | `client/src/game.rs` (`update_chunks`, `compile_dirty`), `mesh_queue.rs`, `mesh_ahead.rs`, `fill_gate.rs`, `render-vk/src/terrain/renderer.rs` |
| 4 | **mimalloc** as the global allocator (client and `mc_serve`). Also hand freed pages back after idling, and free big mesh buffers off the main thread | The allocator was 13-17 % of the server's `back` / `busy` profiles (`PERF.md` 2) and appears as stalls with many workers on the Windows heap. Expect fewer instructions on the tick thread (instruction-count A/B per our perf rule) and fewer frame spikes on chunk borders | S | Behaviour-neutral, **unless** something depends on addresses or allocation order. Check `mc-jvm` identity hashes and any pointer-keyed iteration first. Whole suite + goldens | n (identical) | `client/src/main.rs`, `mc-server/src/bin/mc_serve.rs`, `Cargo.toml` |
| 5 | **No zlib on the memory pipe.** For an integrated game, ship the chunk payload uncompressed (or level 0 / 1) and skip the client's inflate. Optionally use the **zlib-rs** backend for our-client TCP connections | Deflate at level 6 is the bulk of a chunk packet's cost (`PERF.md`: zlib 27 % of `fly` before the perf layer moved it to a worker). At 240 columns/s this frees an estimated 50-150 ms/s of worker CPU and the client's inflate, which matters on 4-thread laptops where workers compete with meshing | S-M | Packet bytes differ: behind the setting and memory transport only; goldens run with it off. TCP to vanilla-format peers unchanged | y (or implied by Integrated + perf-layer) | `mc-server/src/data.rs` (`chunks_packet`), `mc-server/src/deferred.rs`, `mc-net/src/packets.rs` (`WorldChunks` decode), `client/src/net_client/conn.rs` |
| 6 | **Facing-bucket order** `+X +Z other +Y -Z -X -Y` (per cut-out and solid set) instead of `+X +Y +Z -X -Y -Z other` | Fewer indirect commands. Looked at from above, our order needs 2-3 runs per set for many yaws, theirs 1-2: roughly 30 % fewer terrain draw commands. Matters on Intel iGPU drivers that pay per command (our target) | S | Draw order changes only between buckets of different facings, which cannot be coplanar; the order inside a bucket is kept. Run the screenshot gate | n if byte-identical, else y | `render-vk/src/terrain/vertex.rs`, `draw.rs`, the cull shader (`gpucull.rs` / WGSL) |
| 7 | **Far ring** for SRV-RD. Past `view-distance`, up to `max-lod-render-distance`, send the chunks the save holds. Read them on reader threads, never load or tick them, and pull the ring in while ticks run long. The client keeps them drawn-only | Render distance 20-32 on a server with view 10, at near-zero tick cost (no entities, no ticking) | M-L | None with it off; a far chunk must never enter the server `World` | y (server.properties + client) | `mc-server/src/lib.rs`, `mc-server/src/chunk_map.rs`, `mc-core/src/region.rs` (read-only readers), `client/src/net_client/chunks.rs` |
| 8 | **Two-phase GPU occlusion by box rasterisation** (instead of building a Hi-Z pyramid for M2): draw last frame's seen set, then boxes with forced early depth test into a result buffer, then draw the newly seen sections with GPU-written counts. Self-disable under 10 % hidden; retest every 8 frames; boxes over 25 % of the screen count as seen | On top of our exact section graph, it hides what the graph cannot prove (terrain hidden by other terrain far away). Their measurement: ~50 % of solid vertices hidden from the ground at RD 16. Ours will be less, since the graph already removes caves | M | Exact (conservative) by construction; screenshot gate | n (identical: default on) | `render-vk/src/terrain/gpucull.rs`, `renderer.rs`, a new WGSL |
| 9 | **Chunk insertion off the frame.** Decode a bulk packet into ready `Chunk`s on the reader thread or a decoder thread, so `apply_chunks` only inserts. Cap the frame's insertion time (1 ms) with a backlog limit | Removes column building from the main thread during fills (the cost is not measured yet: measure `apply_chunks` first) | S-M | Packet handling order must stay the same (insert in order) | n | `client/src/net_client/chunks.rs`, `client/src/connect.rs` |
| 10 | **Remeshes before first meshes** in any worker queue (bias), and **bounded, re-chosen submission** (`select_nth_unstable` of the nearest N each frame) for our server prefetch and mesh-ahead depth | Avoids stale work when flying fast (their #3629); keeps edits responsive during fills | S | Scheduling only | n | `client/src/mesh_ahead.rs`, `mc-core/src/world/prefetch.rs` |
| 11 | **Encode a column once for several players; per-section wire cache** (only after #1 gives one column per packet in our own protocol). Compressed frames shared between connections | Multiplayer servers with players close together: each column encoded and compressed once, not once per player | M | Our-protocol packets only | y (with #1) | `mc-server/src/data.rs`, `deferred.rs` |
| 12 | **Distant LOD tiles** (voxel columns, merged faces, generator-sampled where nothing is saved) | Very large view distances. Belongs to the worldgen project (`worldgen-project`), which already plans LOD | L | None (render-only, off by default) | y | new module; `render-vk` arenas already reserve `lod` in the section table |

**Suggested order:** 2 and 6 (small, identical output), then 1 (the user's "loading is slow" complaint), 4, 5. Then 3 if
fills on 30 fps machines are still slow after 1 and 2. 7 belongs with SRV-RD, 8 with M2, 12 with worldgen.

## 9. What NOT to take, and why

- **wgpu.** D5 chose `ash` for extended dynamic state, arena control and `DrawIndirectCount`; Horizon works around the same
  wgpu gaps (patched `wgpu-hal`, Metal multi-draw emulation in `R/gfx/flat.rs`). No reason to switch.
- **Their mesher and light engine.** These are modern (26.3) rules: paletted sections, directional light occlusion,
  different culling. Our 1.6.4 meshes and light are part of the parity base (mesh hashes, GL trace, goldens). Take the
  scheduling ideas only.
- **Paletted containers in our core storage.** This would touch every reader of `Section.blocks/data/light` and the save
  format, for memory we don't lack. If wanted at all, use a paletted wire format for our own packets, after #1.
- **The constant `chunks_per_tick = 64`.** Fine on their test desktop. On weak iGPUs (our target) it would flood the
  client. Compute the rate from the client's backlog (#1).
- **Pure-distance mesh priority.** Our visible-first `DirtyChunkSorter` order (kept by the fill gate) fills the view the
  player looks at first. Keep it as the default and add distance-only as an option at most.
- **Client-side world generation in single player** (their deprecated in-frame path). Our integrated server keeps vanilla
  generation order; the perf layer already moves pure generation to workers.
- **Their FPS headline numbers as targets.** Most of the gain came from fixing their own tick bugs (ticking all loaded mobs)
  and moving to an arena + multi-draw, which we already have.
- **Frame generation (FSR 3.1 optical flow), TAA upscaling, HDR.** The user ruled these out (`CLIENT_PERF_VULKAN.md` 6.1b
  "Not wanted").
- **Direct-sampled LOD now.** It needs the worldgen project's generator API and is approximate by design. Later, as #12.
- **Code.** MIT allows it with the notice, but none is needed: every item above is a design idea, written fresh in our
  style. If a later slice copies a function, it must carry Horizon's MIT notice in the file and in a THIRD_PARTY list,
  and the coordinator must flag it to the user first.
- **Their agent / CLAUDE / AGENTS instructions.** The repo contains its own agent files; they were read as data only.

## 10. Where to look in Horizon (for a builder who wants the details)

| topic | file:line |
|---|---|
| Job heap, workers, mailbox, mesh pool | `R/streaming.rs` 170-310, 557-700 |
| Bounded, re-chosen light / mesh submission | `R/streaming.rs` 1430-1555, `nearest_first` 2179 |
| Re-ranking on centre moves | `R/streaming.rs` `requeue` 879, `rank_again` 2134 |
| Upload budget | `L/game.rs` 358-360, 14425-14490 |
| Client chunk decode thread and frame budget | `L/game/remote_chunks.rs` 1-230, `L/game/remote.rs` 492-496, 1390-1450 |
| Batch ack | `L/game/remote.rs` 2672 |
| Server batch quota and sending | `L/lan/hub.rs` 1620-1800, 2687-2700; `L/lan/guest.rs` 188-191, 376-379 |
| Section wire cache, warm pool | `L/lan/chunks.rs` 180-410, 655-800 |
| Shared compressed frames | `L/lan/conn.rs` 1321-1395 |
| Far ring | `L/lan/far.rs` |
| Facing buckets | `R/mesher/sides.rs` |
| Arena, page runs | `R/gfx/arena.rs`, `R/gfx/page_runs.rs` |
| GPU occlusion | `R/gfx/cull.rs`, `R/gfx/cull.wgsl` |
| Off-thread cave graph | `R/gfx/occlusion.rs` |
| Light | `R/light.rs`, `docs/performance/lighting-worker-results.md` |
| Thread priority, allocator | `crates/horizon-threads/src/lib.rs` |
| Their perf story | `docs/graphics.md` ("Results", "What changed"), `docs/visibility-benchmark.md` |

## 11. Development workflow (follow-up 2026-10-31)

Read from `.github/workflows/*.yml`, `tools/{parity,parity_reach,parity_shim,gate,supervise,pr_ready,port_ledger}.py`,
`tools/ci/`, `.githooks/`, `docs/{release-flow,parity-workflow,profiling,benchmark,how-horizon-is-built}.md`,
`CONTRIBUTING.md` and the root `Cargo.toml`. Nothing was run. Their setup is a public GitHub repo where most code is
written by AI agents (Claude). GitHub runners do the cheap checks. Two self-hosted machines that hold the maintainer's
Minecraft copy run the vanilla "harnesses", 326 tests that feed the same inputs to Horizon and the real game. A
nightly is released automatically.

### 11.1 How they work

- **CI.** `ci.yml` "checks":
  - `verify` = three parallel jobs: python, rustfmt + clippy `-D warnings`, and `cargo test --workspace --lib --bins
    --tests` plus doc tests. That takes ~4 min on 4-core runners.
  - A docs-only change skips the Rust steps (`tools/ci/rust_changes.py`).
  - Dependencies are cached with `Swatinem/rust-cache`, saved only from main and read by pull requests.
  - **nextest was tried and dropped:** one process per test reloads big tables, and it was no faster on their runners
    (#4978).
  - **Examples are left out of the test build**; there are ~275 and they were most of the build and link time.
- **Harness selection by traced inputs.**
  - `tools/parity.py` runs each harness under a tracer that records every file it read: Python modules, Java oracle
    sources, and the Rust sources of the probes it built (from Cargo dep-info).
  - `parity_reach.py` narrows those Rust files to the **items reachable from the probe's entry points**, a
    name-matching, over-approximating graph of fns, types, impls and macros.
  - A harness reruns only when one of its reached inputs changed; otherwise **its last pass stands** (passes are cached
    by input hash).
  - On their last 20 pull requests this cut the harnesses run from 2255 to 1061. Every harness that failed in CI that
    week was still selected.
  - `parity_shim.py` stands in for `java` / `javac` and **replays an oracle run whose inputs are unchanged**, so a
    Rust-only change pays only for the Rust side.
- **Flake handling.**
  - `gate.py` makes a harness whose script, oracle or probe is new or changed **pass 3 runs in a row**. The 3 runs
    reuse the oracle, so they are cheap.
  - `parity_hosts.json` has a `known_flaky` list, **each with its reason**. Those harnesses get one fresh retry, which
    the summary prints as `RETRIED`.
- **Integration.** `supervise.py` handles several worktree branches at once:
  - `check` trial-merges them with **`git merge-tree`**, in the object database, in about a second for 10 branches:
    each branch alone, every pair, then the largest set without conflicts.
  - `integrate` merges that set, gates it **once**, and on failure **retries each half** so the good branches still
    land.
- **Heavy checks batched on main.**
  - `parity-main.yml` runs on main one run at a time, covering every merge since the last green commit.
  - On a failure, `parity_main.py bisect` **bisects the batch's merges, runs only the failing harnesses, and comments on
    the guilty pull request**.
  - The nightly audit (`nightly.yml`) runs every harness from scratch, compares the results with last night's, and
    **opens or closes a `parity-regression` issue per harness** automatically.
- **Release.** A batch train:
  - `release_train.py` starts a nightly after 5 player-facing merges have settled, or after 6 h;
  - it is published **only if the packaged build's smoke test drew a world** and no `release-blocker` issue is open;
  - checksums are signed.
- **Agent tooling.**
  - `pr_ready.py`: one command that runs what CI would, for the touched crates, and prints a Markdown block for the PR.
  - The `overlap-note` workflow comments when two open PRs change the same functions.
  - `horizon-ctl`: a JSON / MCP control socket, so agents can read the live game's state and act like a player.
  - `port_ledger.py`: every vanilla method mapped to its Rust ports, with call-graph **"seam" checks**: a method ported
    on one path (in-frame / server-client / server) whose callee one of the paths never reaches.
- **Profiles.**
  - `dev`: `debug = "line-tables-only"` (smaller and faster to link).
  - `fast`: release without LTO, 16 codegen units, incremental, for iteration; harness probes build with the same
    settings.
  - Shipped `release`: `lto = "thin"`, `codegen-units = 1`.
  - Runners use sccache. No mold or lld anywhere.
- **Instrumentation.**
  - `HORIZON_SPIKES=MS` prints the spans of slow frames and ticks, with wall vs thread-CPU time per span
    (`R/spans.rs`).
  - Benchmarks: `graphics_bench.py`, and `perf_bench.py` against **vanilla + Fabric with a dev-only driver mod flying
    the same path**. Results go to `benchmarks/*.json`, compared with `--compare`. A JFR reader exists for Java-side
    profiles.
  - **No continuous perf regression gate.**
- **Not present.** No mutation testing, no fuzzing, no property tests, and no screenshot gate beyond the release smoke
  test.

### 11.2 What we can take (ranked)

| # | idea (Horizon source) | what it buys us | effort | what we already do as well or better |
|---|---|---|---|---|
| 1 | **A `dist` profile for player builds**: `inherits = "release"`, `lto = "thin"` (or fat), `codegen-units = 1`. Only `package_personal.py` uses it; tests keep `release` / `checked` (root `Cargo.toml`) | Faster game and server for the user; typically 5-15 % CPU (estimate, A/B by instruction counts). LTO does not change float semantics (no fast-math), so behaviour is the same. Costs a few minutes per package build | S | Our `checked` profile (overflow checks at release speed) has no Horizon equivalent |
| 2 | **Auto-bisect a failed `land.py --full`** over the merges since the last green full gate, rerunning only the failing tests / scenes, and naming the guilty merge (`parity_main.py bisect`) | WORKFLOW says "find the culprit from git log" by hand. This turns a failed 70-min gate into a named commit without the coordinator digging | S-M | Our gate is broader: whole suite, goldens and 414 screenshot scenes |
| 3 | **`git merge-tree` trial merges + halving** in `land.py` for several branches: largest conflict-free set, one preland, on failure land each half (`supervise.py check/integrate`) | Replaces the manual "Haiku INTEG branch" step (memory: chains fail on key-list conflicts); conflicts are named in about a second, before any build | S-M | `land.py` already merges several branches and regenerates `NOT_PORTED` on conflict |
| 4 | **Flake gate for new or changed tests**: preland reruns the changed test functions 3x (`testpar.py --repeat` exists). Plus a `known_flaky` list where each entry needs a reason and a retry is printed `RETRIED` (`gate.py`, `parity_hosts.json`) | Fewer land failures from real-clock or port flakes (preland's own header lists such failures); flakiness found while the branch is fresh | S | `land.py` already re-renders failed screenshot scenes once and reports them as flaky |
| 5 | **Nightly unattended full gate on the VM**: `land.py --full`-style verify of `main` (no screens, or screens on the PC when idle), diffed against last night, writing new failures into QUEUE (`nightly.yml` + `parity_issues.py`) | Regressions show up the morning after a land, not at the next build gate (when several slices are mixed) | S-M | Our golden suites are richer than their harness set per area; VMs already exist (`remote.py`) |
| 6 | **Finer test selection and pass caching** (`parity_reach.py`): select golden-reading tests per module / item reached, not per crate + dependents; skip a test whose reached inputs are unchanged since a pass | Shorter `preland --quick` for mc-core / mc-server changes (today any touch reruns the crate and every dependent) | M-L | Our goldens are recorded once (`oracle/golden`), so we never need their oracle-replay shim; test selection by crate + lock graph (`preland.py`) is already decent |
| 7 | **Smoke test of the packaged build** before handing it over: start the zipped client from `dist`, join an integrated world, check a world frame was drawn, and the same for `mc_serve` (release train `--smoke`) | Catches packaging-only breaks (missing assets or DLLs, launcher paths) that tests on the dev tree cannot see | S | The screenshot gate covers rendering itself far better than one smoke frame |
| 8 | **Seam check from a port ledger**: a vanilla method ported on the integrated path but not reached from the remote / `mc_serve` path, found by comparing call graphs (`port_ledger.py`) | Finds singleplayer-vs-multiplayer divergences of the kind playtests report, statically | M | `np_triage.py` / `NOT_PORTED.md` already track unported methods; golden suites cover the server path |
| 9 | **A live control socket for agents** (JSON state + actions, optionally MCP; `horizon-ctl`) | Builders can check a feature in a running game (state, inventory, block at, screenshot) instead of writing a scripted scene each time | M | `MC_SCRIPT` scenes + `screens.py` are deterministic, which is better for gates; a socket is for ad-hoc checks |
| 10 | **Explicit test targets** (`--lib --bins --tests`, no examples / bench bins) and `[profile.dev] debug = "line-tables-only"` | Less building and linking in preland / testpar if our crates carry bench bins (to check: `mesh_bench`, `*_bench` bins); smaller dev targets on the 250 GB VMs | S | sccache shared across worktrees and VMs (D189) already; we test in `release` / `checked`, not `dev` |

### 11.3 Not worth taking

- **nextest.** They measured no gain with large static tables; our `testpar.py` already runs test binaries in parallel.
- **Public-repo machinery**: the fork / label flow (`run-parity`), CODEOWNERS, signed checksums, the claim and triage
  commands, and auto-published nightlies. Our repo is private, with one user and packaged personal builds.
- **Running the oracle (Java) in every test run, plus a replay shim.** Our goldens are captured once and stored, which is
  cheaper and deterministic.
- **Lowering our gate to their level.** They have no mutation testing (`mutate.py` + survivors triage), no screenshot gate
  (414 scenes), no fuzzing (`nbtfuzz`) and no `checked` overflow profile. Those are ours to keep.
- **Their mold / lld choice.** They use neither, so there is nothing to learn there. For our Windows link times, `rust-lld`
  would be our own experiment, not a Horizon idea.
