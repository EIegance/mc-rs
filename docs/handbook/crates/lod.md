# Distant terrain (LOD): mc-lod, the client lod_* modules, render-vk LOD pass, the server LOD service

Part of the project handbook (`docs/handbook/README.md`). Verified against the code at commit ed83f181a on 2026-11-27.

The LOD system draws terrain far beyond the real render distance (80 chunks by default, up to 256). It is an **extension** (rule 3 of
`CLAUDE.md`): with the setting `lod` off nothing runs and the game is vanilla. It is **Vulkan only** (the GL renderer keeps the vanilla far ring
only). The system is spread over five crates; this file covers all of it end to end.

## 1. Purpose

- `crates/mc-lod` ("L1"): the pure data model of distant terrain. Voxels, 32^3 sections, keys, a palette codec, the mip pyramid, the DH-style
  column plane for the far levels, the meshers (voxel quads and column quads), node selection, the horizon field, an on-disk store with an LRU
  byte budget, a nearest-first worker pool. No GPU, no network, no clock, no block registry. Everything in it is unit-tested without a device.
- `crates/mc-core/src/lod_*.rs` and `lod_seed/`: producers. The voxelizer (real chunks -> level 0 sections), the ingest service (workers, save
  import), the **seed sampler** ("seedgen": sections computed from the world seed and generator config, never from a chunk), the seed source
  (worker pool answering the view's asks), and the cache admin used by the launcher.
- `crates/client/src/lod_*.rs`: the client side. Settings words, the cache owner (`LodClient`), the view that plans, meshes and uploads
  (`LodView`), the glue to the Vulkan pass (`lod_draw`), the biome tint clipmap, the ring rule, the mesh disk cache, the server protocol state,
  load order, horizon glue, the shot harness.
- `crates/render-vk/src/lod/` and `shaders/lod*.wgsl`: the Vulkan pass. GPU-driven selection (compute walk of the node pyramid), indirect
  draws, arenas, texture tables, AO/light side data, the vertex and fragment look.
- `crates/mc-server/src/lod_service.rs` + `crates/mc-net/src/lod_channel.rs`: the **opt-in** server LOD service (`MCRS|Lod`), default off.
  `crates/mc-server/src/gen_net.rs` + `mc-net/src/gen_channel.rs`: `MCRS|Gen`, how the server tells clients the seed and generator config so
  they build LOD of unexplored land themselves.

No binary is built from these crates alone. The code ships inside `mc-client.exe` (client + render-vk) and `mc-server` / `mc_serve`
(service). The launcher shows and prunes the cache (`mc-core/src/lod_cache_admin.rs`).

### The user's rules (the "why" of the design)

1. **LODs are built client-side by each client, also on dedicated servers** (user 2026-11-11: "Everyone is to bear the load on their
   system"). The server shares the seed and worldgen settings (`MCRS|Gen`, property `lod-share-worldgen`, default true); clients run the same
   sampler code. The server-built LOD (`lod-server-cache`) is an opt-in optimisation, default off.
2. **Standard LOD targets discrete GPUs.** Weak integrated GPUs will not use the standard LOD at all (user 2026-11-15); they get, later, a small
   server-hosted LOD of 6-16 chunks (QUEUE `LOD-IGPU-SERVER`, low priority, not built). Do not plan the standard pass for iGPUs.
3. **Look target: Voxy / Distant Horizons style.** Real block textures near, no tiled textures on big voxels (one stretched texture per voxel
   face, sampled at the matching mip), only subtle (about 5 %) fixed colour variation on far faces, flat tile-mean colour on the DH-style far
   columns, no noise at level 0. The disk cache keeps LODs detailed (a revisit must not re-coarsen).
4. **Never a gap.** A node with unready children draws its finest ready ancestor at any level (user 2026-11-25). **No dither on first
   appearance**; dither/crossfade only when an already drawn piece changes level of detail.
5. **Off by default; no separate look switches.** `lod` defaults to off (user 2026-11-04). Look fixes get no setting ("they are simply how LOD
   looks"); A/B knobs are `MC_LOD_*` environment variables only.
6. The Deep's dust and fog (below y = 0) are wanted; LOD never removes or thins them.
7. The user is CPU-bound while playing: seed workers run at below-normal priority (and refine at a reduced budget underground).

## 2. Where it sits

```
mc-lod (pure)  <-- mc-core (lod_vox, lod_ingest, lod_seed, lod_seed_src, lod_cache_admin)
   ^   ^                 ^                       ^
   |   |                 |                       |
   |   +-- render-vk (src/lod, shaders)    mc-server (lod_service, gen_net)
   |            ^                                 ^
   +----- client (lod_*.rs, game/remote.rs hooks) +-- mc-net (lod_channel, gen_channel)
```

- `mc-lod` depends only on `flate2` (zlib), `zstd` (C, static) and `libz-sys` (`crates/mc-lod/Cargo.toml`); dev: `tempfile`.
- Used by: `mc-core`, `mc-server`, `render-vk`, `client` (all list `mc-lod`; `mc-net` has the channel framing only). `render-vk` knows `mc_lod` types but not the block registry: the client builds the tables (`lod_tables.rs`).
- Data flow in one line: **chunks or seed -> voxelize / sample -> `LodStore` (disk) -> plan (select) -> mesh -> upload -> GPU walk -> draw**.

## 3. Module map

### `crates/mc-lod/src` (about 11 400 lines)

| file | holds |
|---|---|
| `lib.rs` | module list, `SECTION_DIM` 32, `MAX_LEVEL` 7, `DEFAULT_TOP_LEVEL` 5, test fixtures (`testutil`) |
| `voxel.rs` | `Voxel` = `u32` (state 16 bits = block id << 4 / meta, biome 8, light 8 = sky << 4 / block); `ClassTable` (Opaque / Translucent / Plant, flags: ice, leaves, card, thin, link; shapes slab / stair); `KNOWN_AIR`, `OPEN_AIR` (biome 255 = no data) |
| `key.rs` | `SectionKey` (u64: x, z 24 bits each, y 9, level 3, dim 4), `RegionId` (store file granularity), `client_cache_dir` |
| `section.rs` | `Section` (voxels + `Source` Real / Seed / Mixed + stamp + content version + 6-face opaque-edge mask + optional fill plane + optional column plane), `content_hash`, `version_of` |
| `codec.rs` | the section byte format, `FORMAT = 8` (palette + bit-packed indices, deflate or zstd, optional fill and column planes) |
| `store.rs` | `LodStore`: one append-log file per region, in-memory index, LRU byte budget, compaction, `purge_stale_seed` |
| `mip.rs` | level L+1 from the 8 children, the "visible from outside" rule with about 12 numbered rules, incremental pyramid update, `seal_caves` |
| `colplane.rs`, `column.rs` | column plane (levels >= 3: up to 4 exact-height segments per column) and `column_version` / `is_buried` for the server protocol |
| `mesh.rs` | voxel mesher: section + 6 neighbours -> 8-byte quads, greedy per face and slice, water list, skirts, plant cards, leaf layers, AO occupancy and light planes |
| `colmesh.rs` | column mesher for levels >= 3 (top faces at exact height, exposed side parts) |
| `surf.rs` | surface-true coarse tops from the fill plane (`FLAG_SURF`, step walls) |
| `morph.rs` | level morph: per column-top "rise" toward the parent's top, carried in the quad's biome byte |
| `select.rs` | `Node`, `SelectParams`, `select`, `pyramid`, `Layers` (resident bookkeeping), `SEAM_L0` rule |
| `zoom.rs` | detail by the real FOV (`factor_of_proj`, `ZoomSel`, `select_planned`) |
| `horizon.rs` | conservative terrain-horizon field that only orders work |
| `pool.rs`, `hash.rs`, `seam_faults.rs` | `JobPool` (nearest-first, epochs); Fx hasher for node maps; seam-fault tests; also `tests/side_budget_probe.rs` |

### `crates/mc-core/src` (producers)

| file | holds |
|---|---|
| `lod_vox.rs` | voxelizer: `Chunk` -> `ChunkColumn` of level-0 slabs; `ChunkSnapshot`; `commit_l0` / `commit_columns`; `class_table` from the block registry |
| `lod_ingest.rs` | `LodIngest`: two one-thread pools (live chunks, save import), `tick_flush` mip batching, `submit_remote`, `SeedSink` |
| `lod_seed.rs` | `Sampler` (seed sections, levels 0..), `SeedInfo` (seed, bounds, config; `to_wire` / `from_wire`), `SAMPLER_VERSION = 9`, `stamp()` |
| `lod_seed/columns.rs` | F2: column planes written straight from the surface sample (levels >= 3) |
| `lod_seed/forest.rs` | forests on seed land: real trees at levels 0-1, rasterised at 2-3, canopy statistics from 4 |
| `lod_seed/populate.rs` | V2-7: near land (levels 0-1) from a scratch `World` populated by the server's own code, region-wise, shared region cache |
| `lod_seed_src.rs` | `SeedSource`: worker threads, `want()` queue swap, pause, stats |
| `lod_cache_admin.rs` | launcher view of `lodcache/`: list, delete, prune by age |

### `crates/client/src` (`lod_*.rs`, about 12 300 lines)

| file | holds |
|---|---|
| `lod_cfg.rs` | the one door to the settings: `KEYS`, `Params`, `params()` (cached by settings generation), `fog_range`, `Quality` (4 / 2 / 1 px) |
| `lod_client.rs` | `LodClient`: owns the cache (ingest, seed source, remote session), opens it on a thread (`LodOpening`), single-player `cache_root`, `RemoteStart`, `draw_tick`, seed pause/apply |
| `lod_render.rs` | `LodView`: plan on the `lod-plan` worker, mesh jobs on `lod-mesh`, per-tick upload budget, retention, `LodTarget` trait (the GPU side) |
| `lod_draw.rs` | glue to `render_vk::lod`: cover mask, block tables on a worker, `pass_hook`, `fog_extent` / `fog_ease`, `DrawArgs` |
| `lod_order.rs` | ring-wise load order (`Rings`, base ring, 95 % release) |
| `lod_horizon.rs` | glue of `mc_lod::horizon` (worker classifying plan nodes Seen / Near / Hidden) |
| `lod_mesh_cache.rs` | mesh disk cache `meshes/pack-<n>.msh`, `MESHER_VERSION = 2` |
| `lod_tint.rs` | biome tint clipmap (6 levels x 256^2 texels x 3 kinds) |
| `lod_tables.rs` | per (state, face) tile and tint kind, tile colours, per (biome, kind) tint; rebuilt when the atlas changes |
| `lod_ring.rs` | GP-1 R1 "Full Detail Ring": the cover rule shared by terrain passes, mask and mesh queue |
| `lod_remote.rs` | `Session`: `MCRS|Lod` state machine without I/O (Hello, Caps, Want pacing, Unwant) |
| `game/remote.rs` (`lod_tick`) | where the client opens / closes / ticks LOD each game tick; `net_client/mod.rs` registers `MCRS|Lod` and `MCRS|Gen` |

### `crates/render-vk`

| file | holds |
|---|---|
| `src/lod/mod.rs` | `LodRenderer` (arenas, upload, remove, set_* switches), `Tables`, `DrawParams`, uniform builders, cover mask, debug view |
| `src/lod/cull.rs` | section table layout (16 words), `CullPass`, `Selection`, CPU reference of the GPU walk |
| `src/lod/gpu.rs`, `replay.rs`, `tiles.rs`, `side.rs`, `look.rs` | GPU buffers; replay harness for tests; tile array with mips; AO/light side-data slots; CPU mirrors of shader maths (hash, thresholds, morph, haze) |
| `shaders/lod.wgsl` (1261 lines) | vertex (`vs_main`, `vs_indirect`, `place`) and fragment (`fs_main`, `fs_a2c`, `frag`): look, fog, AO, leaves, water, seam |
| `shaders/lod_cull.wgsl` (764), `lod_hiz.wgsl` | compute walk (`cs_cull`, `cs_scan`, `cs_scatter`) and the Hi-Z occlusion helper |
| `shaders/parts/lod_fog.wgsl`, `seam.wgsl` | shared WGSL included by `terrain.wgsl` and `lod.wgsl` ("same inputs, same colour" tests) |
| `tests/lod.rs` | device tests (lavapipe on VMs) with validation layers, 37 tests |

### Server and net

| file | holds |
|---|---|
| `mc-server/src/lod_service.rs` (+ `lod_service_tests.rs`) | `<world>/lod/` store built from region files, serving `MCRS|Lod`; limits, brake, Dirty refresh |
| `mc-server/src/gen_net.rs` | sends `MCRS|Gen` to registered clients (cached wire form, re-sent on config change) |
| `mc-net/src/lod_channel.rs` | `MCRS|Lod` messages, `VERSION = 9`, fragments |
| `mc-net/src/gen_channel.rs` | `MCRS|Gen` messages and `Assembler` |

## 4. Main types and data flow

### Data model

- **Level L**: one voxel = 2^L blocks; a section covers `32 << L` blocks a side. Levels 0..=7 can exist (3 bits in the key), the pyramid is built to
  level 5 by default (`DEFAULT_TOP_LEVEL`, 1024 blocks a section). Vertical range follows the world bounds (-128..512 in tall worlds); only non-empty
  sections exist, an absent section reads as open sky to the mesher.
- **Column node** (`select::Node`): the quadtree unit. A node at level L is a `32 << L` block square; its stack of sections (all y) is drawn together.
  The server protocol and the GPU walk both work in nodes.
- **Source**: `Real` (voxelized from chunks), `Seed` (sampler), `Mixed` (a mip over both). `stamp` for Seed = hash(config, engine version, sampler
  version): another stamp means the section is stale (`LodStore::purge_stale_seed`). `version` = content hash, used by caches and the wire.
- **Fill plane** (V2-4, levels >= 1): one byte per voxel = opaque fraction; the mesher puts a column's top face at the fill height
  ("surface-true", `surf.rs`) so coarse land does not jump up at level borders. Absent plane = derived from the voxels.
- **Column plane** (F1, levels >= 3): per 32 x 32 column up to 4 segments `{top, bottom, state, sky}` with exact block heights, kinds ground / water /
  leaves / other translucent. Merge rule in `colplane::normalize`. Mips of levels >= 4 merge the children's planes; level 3 reads level-2 voxels.
  This is Distant Horizons' idea ("never downsample the vertical data") and fixed the "far mountains are stacks of 16-64 block cubes" complaint.

### Mip rule (`mip.rs`, deterministic, order-independent)

A 2x2x2 group keeps one representative voxel: plants count as air from level 1 (plant marks on levels 1-2 excepted); water keeps its surface when at
least half of the top layer is water; otherwise the highest class wins (opaque, then translucent); most frequent state, ties to the upper layer then
lower index; light = mean of the non-opaque children; a leaves group stays leaves unless 4+ children are opaque; caves are sealed from level 2
(`seal_caves`, no black holes far away). Edit one rule and `codec::FORMAT` and caches must be considered (section 6).

### Mesh format

8-byte quads (`[u32; 2]`): word 0 = x, y, z (5 bits each), w-1, h-1, face (0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X; 6/7 plant cards), flag bits (water top,
cut), leaf depth; word 1 = state, light, and a "biome" byte that is now a marker lane (skirt `0xF8..`, morph rise `0xF1..0xF3`, morph wall `0xE0..`,
surface-true drop/lift). Column quads (`colmesh.rs`) set **both** flag bits 28 and 29 and use a different layout with heights in `height_unit` steps.
The renderer decodes quads in the vertex shader (one instance per quad, six vertices); tint comes from the clipmap, not from a per-quad biome.

### Per-frame path on the client

1. **Game tick (frame thread, `lod_tick` in `game/remote.rs`):** `LodClient::tick` notes chunks arrived / changed / left, copies at most 4 quiet chunks
   a tick into `ChunkSnapshot`s (3 s quiet after load, 5 s after an edit) and hands them to `LodIngest`. `draw_tick` passes the camera, window and
   settings to `LodView::update`.
2. **Plan** (`lod-plan` worker): `mc_lod::select` / `select_planned` picks leaf nodes (finest level whose voxel stays under `quality_px` pixels at the
   real focal length), adds all ancestors up to the top (the **pyramid**), and orders them by ring (`lod_order`), horizon class and distance.
3. **Seed asks** (`LodView::seed_asks`) go to the `SeedSource`; a **server** instead gets `Want` messages (`lod_remote::Session`).
4. **Mesh** (`lod-mesh` workers, `mesh_workers(cores)`): section + six neighbours -> quads (or column quads for levels >= 3); results cached on disk.
5. **Upload** (frame thread): at most `MAX_UPLOADS` (128) meshes, `MAX_UPLOAD_BYTES` (3 MiB), `UPLOAD_TIME` (2.5 ms) per update, through the
   emulator's command stream (`render_vk::emu`), so the game thread never waits for the render worker.
6. **GPU walk** (every frame, `lod_cull.wgsl`): per column node, accept the finest ready level whose voxels are small enough at the frame's camera and
   zoom; a node refines only when all four children are ready. Frustum, range, face culling and (default on) Hi-Z occlusion; `cs_scatter` writes one
   `VkDrawIndirectCommand` per surviving section; one `vkCmdDrawIndirectCount` per arena. Without `drawIndirectCount` (or `MC_LOD_CPU=1`) a CPU path
   draws one instanced draw per section.
7. **Draw order:** after the opaque terrain, before the translucent terrain; LOD water with the water pass; shares the depth buffer (reverse-Z).

### Real vs LOD at the seam

- A **cover mask** (one bit per chunk column in a window) marks columns the real renderer draws; LOD fragments over them are discarded. Both come
  from one snapshot, so no hole and no overlap in steady state. `lod_ring.rs` does the same for the "Full Detail Ring" option.
- **Level 0 at the seam** (`select::SEAM_L0` = 32 blocks, mirrored in `lod_cull.wgsl` `accepted` and `cull.rs`): near the cover only level 0 is
  accepted; the limit doubles per level (a staircase 0, 1, 2 ... away from the real chunks). Level 0 is block exact, so shores and silhouettes match.
- **Level morph** (`morph.rs`, `look.rs morph_weight`): column tops rise toward the parent's top before the switch distance; thin dither for walls and
  trees only. **Level Blend** (`lod_fade_band`) is the strength of the crossfade band (default 10 %, 0 = hard switch).
- **Skirts** hide cracks between levels; **cut walls** (column mesher, levels <= `CUT_MAX_LEVEL`) are kept for the cover mask.
- Fog moves out to the LOD distance (`lod_draw::fog_extent`, eased over about 1.5 s); `lod_fog` picks the curve; optional `lod_haze`.

### Where seed and real data come from

| case | sections come from |
|---|---|
| single player / LAN host | chunks the client holds (voxelized after a quiet time) + an import of the save's region files within `lod_distance + 32` chunks + the seed sampler for the rest |
| dedicated server, default | chunks the server sends + the seed sampler (needs `MCRS|Gen`; without it, only received chunks) |
| dedicated server with `lod-server-cache=true` and `max-lod-render-distance` > 0 | the server's store over `MCRS|Lod`; the client also still runs its seed source for what the server lacks (unverified detail) |

Real overrides Seed: a Real write always wins; Seed writes skip columns whose chunk is Real (the per-column merge in `commit_l0`); coarse nodes over
both are `Mixed`. The sampler never creates a `Chunk` or a `World`, never opens a region file and reads no clock (a pure function of seed, config,
bounds, node). Exception by design: the near populate path (levels 0-1) uses a *scratch* `World` private to the worker.

## 5. Threading and timing

| thread | where | job |
|---|---|---|
| game / frame thread | `client` | notes chunk events, copies snapshots, `LodView::update` bookkeeping and uploads; never reads files, decodes sections, meshes or generates (tests assert thread names start with `lod-`) |
| `lod-open` / `lod-close` / `lod-cache-key` / `lod-cache-used` | `lod_client.rs` | open and close the cache folder, derive the key, touch `used.txt` |
| ingest workers (2 pools of one thread) | `mc-core::lod_ingest` | live chunks (nearest first) and save import (one long job, epoch-cancelled); mips in batches after 400 ms quiet, at most 3 s, or 128 pending sections; commits serialised by one lock |
| `lod-seed-<i>` | `mc-core::lod_seed_src` | `lod_seed_threads` workers (Auto = cores / 4, 1..6; manual 1..16), below-normal priority, 256 MB stack, nearest-first, queue replaced by `want()` |
| `lod-seed-start` / `-info` / `-close` | `lod_client.rs` | start the source, read `SeedInfo` from the save, drop the old one off-thread |
| `lod-plan` | `lod_render.rs` | selection, store existence queries |
| `lod-mesh-<n>` | `lod_render.rs` (`JobPool`) | read sections, mesh, encode for the mesh cache |
| `lod-mesh-cache` | `lod_mesh_cache.rs` | pack file I/O |
| `lod-tables`, `lod-tint` | `lod_draw.rs`, `lod_tint.rs` | block tables on atlas change; clipmap rows |
| horizon worker | `lod_horizon.rs` | sweep when the eye moved 8 blocks or the plan changed |
| render worker | `render_vk::emu` | consumes the command stream; the LOD pass records here |
| server: `lod-send` reads, ingest threads, `lod-list`, `lod-svc-open` | `lod_service.rs` | all reads, voxelizing, mips and compression; the tick thread only routes messages |

Locks and rules:

- `LodStore`: one mutex over index and file handles, never held across slow file work; a second tiny mutex for state the tick threads read
  (`take_evicted`, `protect_around`, counters). Lock order: big then small. Encode/decode run outside both.
- `JobPool::submit` is a heap push under a lock; jobs run lowest priority value first; stale jobs are dropped with `cancel_queued` (epochs).
- Frame thread budget: seed workers pause for 3 s after a cache open (`SEED_PAUSE`: real chunks first) and while the fill gate says so;
  `lod_tick` time is accumulated in `lod_ns` and logged (`[lod]` lines with `MC_LOD_LOG`).
- Determinism: nothing may depend on `HashMap` iteration order (the Fx hashers have arbitrary order); mips and meshes tie-break by position.
  Seed output must be byte-identical across worker counts and request order (test `lod_seed/tests.rs`).

## 6. Files, formats and versioning

| item | value / place | bump when |
|---|---|---|
| `codec::FORMAT` | `8` (`mc-lod/src/codec.rs`): header (format, flags, stamp u32, version u32, edge mask), palette + bit-packed indices, flags for zlib / zstd / fill plane / column plane | any change of what bytes mean, or a mip/mesher rule whose old cached output is wrong |
| `lod_channel::VERSION` | `9` (`mc-net/src/lod_channel.rs`): **bump together with `FORMAT`** (sections go over the wire in store bytes) | same |
| store file | `d<dim>/r.<x>.<z>.lod` (`MAGIC "MCLOD\x01\0\0"`), records `key u64 | len u32 | payload`, `len = u32::MAX` is a tombstone, last record of a key wins, torn tail cut, compaction at > 50 % dead | not versioned beyond the codec |
| server store | `<world>/lod/`, `version.txt` = `"lod-server-store 1"`, another content empties the store; budget 4 GiB (`STORE_BUDGET`) | store layout |
| `SAMPLER_VERSION` | `9` (`mc-core/src/lod_seed.rs`): part of the Seed stamp; a bump purges seed sections lazily (they stay drawn until replaced) | any sampler change that alters output |
| `MESHER_VERSION` | `2` (`client/src/lod_mesh_cache.rs`): in every mesh-cache key | any mesher change; also needed for an `MC_LOD_COLUMNS=0` A/B |
| `mc_update::COMPAT` | `56` (`crates/mc-update/src/lib.rs`), bumped by protocol-affecting slices | channel changes |

Folders (the cache is only a cache; deleting it rebuilds it from the save or the seed):

- Single player: `<game dir>/lodcache/local/<save folder>-<16 hex id>/`; the id lives in the save's `lod-world-id.txt`, so a deleted-and-recreated
  world starts empty (`lod_client::cache_root`; if the file cannot be written a stable id from path + seed is used).
- Server with the LOD service: `lodcache/<host>_<port>/<world_uid hex>/`. Without it: `lodcache/<host>_<port>/client-built-<world hash>/`, keyed by
  seed + bounds from `MCRS|Gen` (kept across sessions; without `MCRS|Gen` it is wiped once per connection).
- Inside a cache folder: region files, `used.txt` (the launcher's "last opened"), `meshes/pack-<n>.msh` (mesh cache; a 56-byte record header, zstd
  payload, 16-byte alias records for equal meshes, key = (section key, content version, option flags, `MESHER_VERSION`), checksum checked on a hit).
- Budget: `lod_cache_mb` (default 2048) is per cache folder; the mesh cache takes a share (`LodStore::reserve`), the store the rest. Over budget the
  least recently used region **files** are deleted; the files within `PROTECT_REGIONS` (2 regions = 512 blocks) of the player and the coarse (level 5+)
  files over the player go last. The launcher prunes folders not opened for `lod_cache_prune_days` (default 30, 0 = never).

`MCRS|Lod` (all big endian, payload first byte = `VERSION`): C->S `Hello`, S->C `Caps {world_uid, max_distance_chunks, top_level}`, C->S `Want`
(nodes with the client's column version), S->C `Section` (fragmented, <= 8 x 30 000 bytes), `ColumnEnd` (lists the y rows; others are dropped), `Same`,
`Dirty`, C->S `Unwant` (added without a version bump). Anything that does not decode is ignored; a peer with another `VERSION` is ignored and the
client builds its own LOD (never kicked: user 2026-11-11, "no version kick").

`MCRS|Gen`: S->C `Info` fragments of `SeedInfo::to_wire` (seed, bounds, engine and sampler versions, deflated config, then stamps and a world-id
trailer `WID1`). The client may build from the seed only when every stamp the config names is present (`SeedInfo::missing_stamps`).

## 7. Settings and extensions in this crate group

All registry rows live in `crates/mc-settings/src/registry.rs` (grep `lod`); the generated table is `docs/ref/SETTINGS.md`. The client reads them
**only** through `lod_cfg::params()` (`KEYS` lists the words). All are `.vk()` rows (Vulkan only) except where noted.

| key | default | meaning |
|---|---|---|
| `lod` | off | master switch; off = nothing runs, no channel registered for LOD, vanilla path |
| `lod_distance` | 80 | chunks 16..256; the server's `max-lod-render-distance` caps it (`Params::distance_for`) |
| `lod_quality` | balanced | `fast` 4 px / `balanced` 2 px / `fine` 1 px per voxel at the real focal length |
| `lod_fog` | far | `far` (75 % to 100 % of the extent), `scaled`, `off` |
| `lod_haze` | off | aerial-perspective haze from the real chunks' edge outward (`0.8 * t^2`) |
| `lod_ring`, `lod_ring_chunks` | off, 8 | real chunk meshes only to N chunks, LOD's finest level beyond |
| `lod_plants` | on | plant cards on level 0 near the seam; tuft marks on levels 1-2; ground tint farther |
| `lod_fade_band` | 10 % | Level Blend, 0..30 step 5, 0 = hard switch |
| `lod_cache_mb` | 2048 | disk budget per cache folder |
| `lod_seed` | on (needs `lod`) | build unexplored land from the seed on the client |
| `lod_seed_threads` | Auto | Auto = cores / 4 (1..6), or 1..16 |
| `lod_seed_populate` | on | "Accurate Near Trees": levels 0-1 from a populated scratch world; off = trees by statistics |
| `chunk_fade_in` | on | read by `lod_cfg` but **no job left**: since 2026-11-25 no node fades in on first draw (kept as `FileOnly`) |
| `lod_share_worldgen` | on, next world | registry row mapped to `lod-share-worldgen` for the integrated server (`integrated_start.rs`) |
| `max-lod-render-distance` | 0 | dedicated server: cap in chunks (0 = no LOD data from the server); also governs the far ring `MCRS|Far` |
| `lod-server-cache` | false | dedicated server keeps the store and serves `MCRS|Lod` |
| `lod-share-worldgen` | true | dedicated server.properties key (read in `mc-server/src/settings.rs`, no own registry row; `lod_share_worldgen` above is its registry row for a LAN world); sends `MCRS|Gen` (`gen_net.rs`); a world without a seed generator sends nothing |

Planned rows that do **not** exist yet: `lod_server_builds` / `lod-server-seedgen` (server builds seed LOD for weak clients), `lod-deltas`
(`SEEDGEN-LOD-PLAN.md` S7, S8). The doc rule "every server extension also gets a single-player switch" is satisfied by `lod_share_worldgen`.

Vanilla is kept because: `lod` off means `lod_cfg::Params::enabled` is false, `distance_for` returns 0, `LodClient` is never opened, the cover mask
and ring snapshot are absent (every question answers "the real terrain draws it"), and fog is vanilla's. The look work has no switches (user).

Environment knobs (dev / A/B only, no settings row; grep `MC_LOD_` for the full list): `MC_LOD_LOG` (log lines `[lod]`, `[lod-ttd]`, `[lod-flips]`),
`MC_LOD_DEBUG=n` (shader debug views: 1 level colour, 2 light, 3 face id, 4 quad edges, 5 AO, 6 distance, 8/9 water tops/sides, 10 metric
class, 11 faces without sky light, 12 chunk grid, 13 water tint clipmap), `MC_LOD_DEBUG_LEVEL` (force a minimum level), `MC_LOD_CPU` (CPU draw path), `MC_LOD_NO_HIZ`,
`MC_LOD_ZOOM=0`, `MC_LOD_V22=0` (legacy refine pacing), `MC_LOD_KEEP=0`, `MC_LOD_MESH_CACHE=0`, `MC_LOD_RETAIN_MB`, `MC_LOD_COLUMNS=0`,
`MC_LOD_HIDE_COARSE=1`, `MC_LOD_NEAR_CAP=<blocks>`, `MC_LOD_BAND`, `MC_LOD_MORPH`, `MC_LOD_SEED_THREADS`, `MC_LOD_SEED_POPULATE`, `MC_LOD_SHOT_DIR`.

## 8. Entry points

- Client open: `Game::lod_tick` -> `lod_tick_inner` (`crates/client/src/game/remote.rs` around line 1405): decides single player (`LodClient::open`)
  vs server (`open_remote`, Hello, wait `CAPS_WAIT` 4 s for `Caps`), reopens on a dimension change (LOD covers the Overworld and the End region folder
  `DIM1`; the Nether is off: ceiling and thick fog).
- Per tick: `LodClient::tick(world, center, now)` then `LodClient::draw_tick(DrawArgs {..})` (`lod_client.rs`).
- Plan/mesh: `LodView::update` (`lod_render.rs`); GPU side: `render_vk::lod::LodRenderer::{upload_batch, set_selection, set_node_ready, set_cover}` and
  the pass hooks used by `lod_draw::pass_hook`.
- Data API a newcomer calls first: `mc_lod::LodStore::{open, put, get}`, `mc_lod::mip::downsample`, `mc_lod::mesh::mesh_section`,
  `mc_lod::select::select`; sampler: `mc_core::lod_seed::Sampler::new(SeedInfo)`.
- Server: `crates/mc-server/src/lod_service.rs` (per-tick entry points return at the first line when the property is off), `gen_net.rs`.

## 9. Invariants and gotchas

- **One `lod.wgsl` writer at a time** (V2-PLAN, PT22-PLAN: the shader is one 1261-line file and every look slice edits it; two builders conflict
  every time). Slices that touch `mip.rs` / `codec.rs` / `lod_render.rs` also serialise. `lod.wgsl` bindings 0..9 are in use (`frame.look.xyzw` all
  used; spare lane: `frame.ao.yzw` only); `lod_cull.wgsl` uses 0..9 too. Check `LOD-TECH-HARDENED.md` section 0 before adding a lane.
- **Format bump checklist:** `codec::FORMAT`, `lod_channel::VERSION` (together), COMPAT if the wire changed, `MESHER_VERSION` if mesh output changes,
  `SAMPLER_VERSION` if seed output changes. Old caches rebuild; nobody is kicked.
- **Never touch real world state from the sampler.** No `Chunk`, no `World` (the populate path's scratch world is private), no region file, no clock.
  Tests count chunk creations.
- **The server never generates for LOD**, and never stores level 0 of explored land more than once: `FarReader` reads region files read-only.
- **Surface only on the wire:** `column::is_buried` sections (all six neighbours opaque toward them) are not sent.
- **Seed vs real mismatch** is by design: "the right forest, not the same trees" until explored; population differs when the server populated in a
  different order, big-oak heights (D31), and cascades. Real data replaces seed data on arrival.
- **Blending / presets:** `corner_tops_cols` returns `None` for configs whose density reads its surroundings (rivers, regions, blend, Beta regions);
  the sampler falls back to the whole grid / per-chunk path (slower). Blend summaries from the server were planned (S6) and are not built.
- **The Deep (y < 0):** not generated for LOD (rows absent); only Real data. Future slice S7.
- **Stand-ins, not holes:** the near stand-in cap (2026-11-25) revoked "never a gap" and was turned off in PT22 (`MC_LOD_NEAR_CAP` brings it back). The
  coarse base must not gate the near rings (`lod_order.rs`). A node that flips ready -> unready is a bug signal (`MC_LOD_FLIPS=1`).
- **Zoom:** at the normal FOV (70..110, sprint, bow, water) the factor is exactly 1.0, so pictures are unchanged; only a real zoom refines (cone,
  capped at `EXTRA_NODES` 2048). `MC_LOD_ZOOM=0` is the A/B.
- **AO side data buffer** is finite (`render_vk::lod::side::SideBudget`: discrete GPU 19 000 occupancy slots + 768 light-plane slots, iGPU 12 288 + 512);
  over it a section uploads with no AO. Counted since LOD-FIX-B; `side_budget_probe` (written for the older 16 Mi-word arena) estimates it.
- **Server-built path is old and narrow:** it is "surface only, explored land from region files". It was the first L5 slice; seed LOD and distant
  players are not in it. Audit rows `LODSVC-AUDIT-2` (commit errors counted, state-file fsync, first-player store wipe on the tick thread, replan
  aborts the running region) were in progress in the QUEUE.
- **Shelved (not landed, user rule "don't land what isn't good"):** `lod-v2-1` e660e7b4a (seam fixes: no seam win, +0.06 ms), LK-7 branch
  `worktree-agent-a3c4d90a` (dithered 2-column band, skirts, fog include: no seam win, +3-7 % GPU), LK-6 plant cards first version (dE worse; retuned
  in V2-8; later the plants returned by user decision LOD-SNOWGRASS), `GEN-POOL-WIDE` a659b58a (no gain), the "near stand-in cap" (reverted in PT22),
  the "invisible until detailed" rule of 2026-11-19 (superseded). Texture-based GPU mesher, bricks half-resolution and similar are open (below).
- **"Seams"** are the recurring user complaint (thin dark line across water, light-blue outline at shallow borders, dark gaps at sand terraces,
  rectangular holes at the border while loading). Causes found so far: fluid side walls of the real mesher against an undrawn column; mip rule 2
  letting one water voxel win a group; a coarse neighbour's rounded-up top culling the wall of a finer neighbour; the near stand-in cap; the
  thin-top dim darkening bright far ground. See `PT22-PLAN.md` section 1 and `LOD-SEAMLESS.md`.

## 10. Tests

Run on the Linux VMs, never on the user's PC (CLAUDE.md):

```
python -I tools/scripts/remote.py test -- --profile release -p mc-lod
python -I tools/scripts/remote.py test -- --profile release -p mc-core lod_
python -I tools/scripts/remote.py test -- --profile release -p render-vk --test lod     # lavapipe + validation layers
python -I tools/scripts/remote.py test -- --profile release -p client lod_
python -I tools/scripts/remote.py test -- --profile release -p mc-server lod_service
python -I tools/scripts/preland.py --quick --vm civo                                      # what a builder runs before landing
```

None of these need golden files (extension work has no oracle captures). Counts of `#[test]`: mc-lod about 240 (mesh 59, mip 41, store 22, surf 16,
codec 14, colmesh 13, select 13 ...), `lod_render.rs` 65, `render-vk/tests/lod.rs` 37, `render-vk/src/lod/cull.rs` 54, `look.rs` 43, mc-core seed
`tests.rs` 42, `lod_ingest.rs` 33, `lod_service*.rs` 30 (`lod_service_tests.rs` runs `MCRS|Lod` end to end on a saved world: store built from region
files, never from a loaded chunk; surface only; Dirty; "off is off").

What the tests pin: mip rules and determinism; codec round trips and old-format readability; store budget, torn tails, compaction; select has no hole
or overlap for random cameras (property test); `horizon.rs` soundness (tolerance 0, a hidden verdict is never wrong); the GPU walk equals the CPU rule;
level-0 seed surface equals the generated chunk surface; seed heights equal the generator (`far_heights_equal_the_grid_on_every_preset`); neighbour regions agree on
their line; the sampler creates no `Chunk`; shader constants equal their `look.rs` mirrors (the mirror tests read the WGSL text); no frame-thread I/O.

Rigs and benches in `tools/scripts` (all real-game, run through the PC GPU gate with no focus; exes are cross-built on a VM; need the bench world,
`MC_CI_DIR`):

| script | what |
|---|---|
| `lod_look_shots.py`, `lod_look_metrics.py`, `lod_spots.py` | the look rig: truth vs LOD pictures at pinned spots (S/E/N/W, OS ocean shore, DS desert, FS forest slope, ZF zoom, PL plains) and the dE / std / seam-step / water-streak metrics |
| `lod_seam_shots.py`, `lodpt18a_shots.py`, `lodpt18b_shots.py`, `lodpt18b_gen.py`, `lodrails_build.py` | seam pictures (ring on/off), hand-picked cameras, bench world at a village, fence/wall structures for the shape work |
| `lodhold_rig.py` (+ `test_lodhold_rig.py`) | no-hole rig: scripted flight / teleport / vertical move / RD drop, counts clear-colour pixels (`count`) and flashes (`pops`) |
| `lodload_run.py`, `lodload_probe.py`, `lod_seed_fill.py` | load-in time-to-detail (`[lod-ttd]` lines), seed fill time and cost |
| `lodcache_probe.py`, `lod_keep_bench.py`, `lod_zoom_bench.py`, `lod_server_probe.py` | cache warm/cold/sampler-bump A/B, keep rules A/B, zoom cycle with/without retention, server-built vs client-built cost |
| `lodgpu_gate.py`, `lodgpu_survey.py` | GPU ms per pass, A/B interleaved; picture gate for lossless perf slices (`MC_CP3_OFF`) |
| `lodlook2_shot.py`, `lodlook2_crop.py`, `lodfix3_shots.py` | named before/after shots and crops |
| `lodwater_find.py`, `lodwater_shots.py`, `lodwater_band.py`, `lodwater_crops.py` | the water-seam rig and its metric |

`crates/mc-core/examples/lod_seed_bench.rs` times the sampler per level and the fill of an empty cache with 1/2/4 workers
(`cargo run --release -p mc-core --example lod_seed_bench -- [--quick] [--radius 80] [--world vanilla|tall|amplified]`, VM only).
Judge GPU changes by GPU ms and pictures (RTX 4060 Ti at 1080p; `--proxy 4k` as the weak stand-in).

## 11. How to add something

**A. A look change in the shader** (most common): (1) claim the single `lod.wgsl` slot (check the QUEUE); (2) edit `shaders/lod.wgsl`; if it needs
new data prefer an existing spare lane, else a new uniform in `render-vk/src/lod/mod.rs` (`uniform_bytes_*`); (3) mirror the maths in
`render-vk/src/lod/look.rs` with a test that also checks the constant against the shader text; (4) pictures with `lod_look_shots.py` and the
metrics, GPU ms with `lodgpu_gate.py`; (5) no settings row unless the user asked (look = no switch); (6) a decision note in
`docs/decisions/pending/lod-<slug>.md`.

**B. A mip or mesh rule:** (1) change `mc-lod/src/mip.rs` or `mesh.rs` with a unit test of the rule; (2) bump `codec::FORMAT` + `lod_channel::VERSION`
if stored bytes change meaning, else `MESHER_VERSION` for mesh-only changes (client `lod_mesh_cache.rs`), and `SAMPLER_VERSION` if the seed path
emits different bytes; (3) the golden-like tests in `lod_seed/tests.rs` pin seed equality with the voxelizer; (4) check `seam_faults.rs`.

**C. A new LOD setting:** (1) registry row in `crates/mc-settings/src/registry.rs` with `.store().vk().needs("lod")` and a hint; (2) add the key to
`lod_cfg::KEYS` and `Params`; (3) regenerate `docs/ref/SETTINGS.md`; (4) pass it to the pass via `DrawArgs` / a `LodRenderer::set_*`; (5) if the
setting is server-side add a single-player twin (`.integrated(..)`, rule `sp-switch-for-server-extensions`) and read it in
`mc-server/src/settings.rs`; (6) keep the off path pixel-identical.

**D. A new block shape or class in far terrain:** `ClassTable` setters in `voxel.rs` (`set_thin`, `set_link`, `set_card`, shapes), filled in
`mc-core/src/lod_vox.rs::class_table` from the block registry; the mesher reads the class; the client table (`lod_tables.rs`) gives its tile.

**E. A server-side LOD feature:** add the message kind in `mc-net/src/lod_channel.rs` (new kinds need no version bump when old peers may ignore
them, as `Unwant` did), handle it in `lod_service.rs` (first line returns when off) and in `client/src/lod_remote.rs::Session`, add a test in
`lod_service_tests.rs`.

## 11b. Changes after this file was written (2026-11-27, commit `b2b1c6d3b`)

- **PT22-WATER (slice 4)**: water and ice sprites are *world tiles* (`FLAG_WORLD_TILE`, ids 8, 9, 79 in `lod_tables.rs`): tiled once per block at every
  level, in voxel and column quads alike; far water (voxels >= 8 blocks, levels >= 3) samples a *still copy* of the animated sprite (one extra layer
  per animated water sprite), levels 0-2 keep the animation; ice counts as the group's "surface" in the mip rule (`ClassTable` ice bit), so a frozen lake
  keeps its ice. No format change, no COMPAT bump. `lod-pt22-water.md`.
- **Robustness** (`audit-0723-*.md`): the codec rejects a column plane with `top > 32 << level` (`BadColumns`) and `mesh_columns` clamps heights to the
  section; the mesh disk cache replaces damaged records, bounds its decompress buffer and keeps one pack per session; a collapse message whose seed
  fails its range check still decodes as `Up::Collapse` (the server uses its own speed).

## 12. Plan documents and open work

`docs/extensions/lod/` (read in this order; the later ones override the earlier on conflicts):

| doc | gist |
|---|---|
| `PLAN.md` (2026-11-03) | the original plan: data model, sections 5-8 (render, protocol, settings, targets), slices L1-L13, user answers in section 13. L1-L4 and the first L5 slice are built; **its server-generates-seed parts (old L6-L8) were replaced by the client-side plan** |
| `GPU-LOD-PLAN.md` (11-10) | performance design: pulled quads, parts, one device heap, GPU node walk, tiers; slices LG-0..LG-8 (LG-3 landed, LG-4 pacing and LG-6 partly in V2-2 / L4) |
| `LOOK-PLAN.md`, `LOOK-IMPL.md` (11-10) | look diagnosis D1-D8 and techniques T1-T7 (textures, leaves, AO, ground cover, tint clipmap, water, seams); user decisions (filtered real textures, AO follows Smooth Lighting, no look switches); the 11-18 answers (stretched texture per voxel face, subtle variation) |
| `SEEDGEN-LOD-PLAN.md` (11-11) | **client-side seed LOD**: the sampler, `GenInfo` (built as `MCRS|Gen`), determinism, real-overrides-seed, pull model, disk cache keyed by stamp, opt-in server builds, planned change deltas (S8). S1-S4 and the populated near land are built |
| `V2-PLAN.md` (11-15) | look first: D1 detail by the real camera (zoom), D2 fast refine, D3 surface-true tops + crossfade, D4 shading bricks, D5 populated seed, D6 plants/grain, D7 seam; slices V2-0..V2-11; seven rounds of user answers (2 px at the real FOV, populated near / statistical far, Level Blend slider, leaf depth 4/3/2/1, distance haze option, load order, no fade-in on first draw) |
| `BEST-LOD-TECH.md`, `LOD-TECH-HARDENED.md` | T1 morphing columns, T2 same-frame GPU mesher, T3 two-resolution shading bricks, T4 histogram-true grain, T5 plant cover / canopy statistics, T6 seam stitch; HARDENED corrects them against the real code (facts A-K) |
| `LOD-TECH-2-HORIZON.md` | T7 horizon field: spend work only on visible land; hidden land is deferred, never culled (built as `mc_lod::horizon`) |
| `MORPH.md`, `FORESTS.md` | the level morph (built, `morph.rs`) and forests on seed land (built, `lod_seed/forest.rs`) |
| `LOD-SEAMLESS.md` (11-16) | seam principle: level 0 at the seam, one formula on both sides (shared WGSL parts), ramp what cannot be shared inside the last chunk; ranked list of 10 seam differences |
| `ZOOM.md` | detail by the real FOV: `focal = 771.2 px x factor`, view cone, retained-section LRU, no pops |
| `PT22-PLAN.md` (11-26) | causes of the 0.7.22 playtest notes (gaps, forgetting detail, no tall grass, dark far ground, shimmer, blocky far terrain) and fix slices 1-9; **decision: DH-style columns from level 3 outward, voxels below, hard swap between column levels, no darkening of bright far ground, far water tiled but still** |

Open work (from `docs/QUEUE.md`; check `git log` first, rows go stale):

| row | state |
|---|---|
| `PT22-LOD` | F1 column plane, F2 sampler columns, F3 column mesher, GAP, SHADE, KEEP-2 landed (0.7.23). Slice 4 WATER landed in git (`19f287b63`) though the queue row still says running. Open: slice 5 SEAM-LOOK (tall grass contrast, leaf light falloff, L1 grass tint), F4 tuning (voxel/column switch level, fog, user checklist) |
| `LOD-V2-5-REST` | shading bricks after the near smooth-light slice: coarse-level bricks, merge-key relax, half-resolution planes; fence rails, stair/slab shapes |
| `V2-3..V2-11` | zoom + LRU (V2-3), fill plane (V2-4), crossfade (V2-6b), populated near seed (V2-7) are in the code; the queue still lists the whole range as todo with V2-5 partial. Remaining by the plan: V2-8 plants far (card clusters, grass side overlay), V2-9 grain tier (partly overtaken by the DH-style columns), V2-10 GPU mesher (discrete GPUs, CPU fallback), V2-11 tuning and the `gpu_gate` table at 32/80/128 chunks (statuses unverified) |
| `LOD-IGPU-SERVER` | weak iGPUs: a small server-hosted LOD of 6-16 chunks instead of the standard LOD; low priority, no code yet |
| `LOD-G3..G5, G7` | mesh shaders as an add-on path, bindless single buffer, async compute selection, impostors past L4/L5; after real-GPU numbers |
| `LODSVC-AUDIT-2` | server LOD service audit fixes (see section 9) |
| not built from `SEEDGEN-LOD-PLAN.md` | S6 presets / Beta blending summaries and structures beyond the populate path, S7 server-built opt-in and the Deep, S8 change deltas (`MCRS.LodSig`) |

## 13. Further reading

- `docs/decisions/pending/lod-*.md` (about 47 files): one per slice; start with `lod-l4.md` (GPU-driven pass), `lodsvc-audit-2.md` (server service),
  `lod-pt22-*.md`, `lod-f1-columns.md` / `lod-f2-sampler.md` / `lod-f3-mesher.md`, `lod-v2-*.md`, `lod-order-2-built.md`.
- `docs/extensions/lod/` (table above); `docs/extensions/perf/GPU-PLAN.md` (GP-1 full detail ring).
- `docs/ref/SETTINGS.md` (generated settings table), `docs/ref/COMMANDS.md` (remote test / bench commands).
- `docs/playtest/NOTES-0.7.22.md` (the user's LOD notes PT22-L1..L10).
- Sibling handbook files: [client-and-render.md](./client-and-render.md) (frame loop, Vulkan renderer, the emulator command stream),
  [server-and-net.md](./server-and-net.md) (plugin channels, `far_brake`, far ring `MCRS|Far`), [mc-core.md](./mc-core.md) (generator, chunks,
  `FarReader`), [worldgen-and-studio.md](./worldgen-and-studio.md) (the generator config the sampler wraps),
  [launcher-installer-update.md](./launcher-installer-update.md) (Terrain cache tab, `COMPAT`), [../ARCHITECTURE.md](../ARCHITECTURE.md).
