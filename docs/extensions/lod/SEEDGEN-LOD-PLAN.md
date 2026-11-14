# Client-side seed LOD (plan, 2026-11-11)

User 2026-11-11: "LOD's for the most part are done entirely on the client side, even when on a dedicated server using Seedgen. The server building LOD's
is meant to exclusively be an optimization for specific users on a weak system ... Everyone is to bear the load on their system." Replaces "who
generates" of `PLAN.md` section 4 and its L6-L8; the sampler content there (heights, biomes, surface, trees, structures, no caves/ores) now runs on each client.

## 1. What the LOD builds from today (main at f8556f718)

There is **no seed path**: nothing produces `Source::Seed` sections. Every section is `Source::Real`, from chunks.

| case | source of the sections | code |
|---|---|---|
| single player | (a) chunks the client holds, voxelized after a quiet time; (b) an import of the save's region files around the player (radius = LOD distance + 32) | `client/src/game/remote.rs:1424-1432` -> `LodClient::start` (`client/src/lod_client.rs:159`); tick `lod_client.rs:392-427` (`submit_chunks` :410, `plan_import` :416); voxelizer `mc-core/src/lod_vox.rs:149`, written as `Source::Real` `lod_vox.rs:199` |
| server with `lod-server-cache=true` | the server's `<world>/lod/` store, built from its region files (`FarReader`, never generates), sent over `MCRS\|Lod`; the client ingests nothing of its own | `remote.rs:1434-1457` (Hello, `Caps`), `lod_client.rs:194-237` (`live = false`), `lod_client.rs:255-310` (`Items` -> `submit_remote`, `Want` pacing), `client/src/lod_remote.rs`; server `mc-server/src/lod_service.rs:1-15` |
| server without it (the default: `lod-server-cache` false, `mc-settings/src/registry.rs:1331`) | after `CAPS_WAIT` (4 s, `lod_remote.rs:16`) the client voxelizes only the chunks it receives (view distance + far ring); the cache `lodcache/<server>/client-built` is **wiped every session** | `remote.rs:1458-1467`, `lod_client.rs:198-202`, chunk hook `remote.rs:2375` |

Unexplored land has no LOD at all. Unused seed pieces: `Source::Seed` + `stamp` (`mc-lod/src/section.rs:12`), `purge_stale_seed`
(`mc-lod/src/store.rs:444`), mixed-source mips (`mip.rs:384`), corner heights (`mc-core/src/overworld.rs:480`, `:524`; Studio only, `farfield.rs:53`).
**The client lacks:** the seed (`Caps` = `world_uid, max_distance, top_level`, `mc-net/src/lod_channel.rs:13`) and the world's worldgen store
(`mc-worldgen-config/src/store.rs:95`: active config, biome registry, stamps, frontier). `MCRS|Content` ships packs that may carry worldgen
(`mc-content/src/pack.rs:35-40`), not a preset/Studio world config. World bounds do reach the client (`mc-net/src/proto2.rs:29`).

## 2. Design

**2.1 Who does what.** Each client generates every column it has no real data for, with the world's generator code, on its own CPU; received chunks
and server change deltas (2.10) override it. Server-built seed LOD is an opt-in for weak clients (2.8). Single player / LAN host read the save (no packet).

**2.2 `GenInfo` (server -> client, `MCRS|Lod` v2, COMPAT bump).** Sent after `Caps` when the property `lod-share-worldgen` is on (server, default
**true**, user 2026-11-11: seed + worldgen settings **including the content packs** the generator reads, owners can turn it off; it only matters once
the owner sets `max-lod-render-distance` > 0): `seed i64, generator type, engine version (mc-worldgen-config ENGINE_VERSION), sampler version, world
bounds, active version number, config sha256, biome registry sha256, stamp sha256 list, frontier sha256 (or none), Deep config hash, the sha256 of
every content pack with worldgen or structures` (packs go over `MCRS|Content` as today, forced on for LOD). Large parts go by hash: the client asks only for
blobs its cache (`<game dir>/cache/worldgen/<sha>`, the `mc_content::wire` cache pattern) lacks (`GenWant [sha]` -> `GenBlob` fragments, the
`lod_channel` fragmenting). Config <= 8 MiB, stamps <= their pack limit, frontier ~140 B a region. A config publish (Studio, `WorldGenStore::publish`)
sends a new `GenInfo` to every client with LOD on. `lod-share-worldgen=false`: no `GenInfo`; clients keep today's behaviour (received chunks only).

**2.3 The sampler (one code path for client, server and Studio).** `mc_core::lod_seed::Sampler::new(seed, Arc<GenConfig>, bounds, deep)` wraps the
generator the server itself uses (`OverworldGenerator::with_config`, the Beta generator when `config.beta`, Beta regions through `beta_blend`), and
emits `mc_lod` sections directly at the requested level, never a `Chunk`, never a `World`, never a file of the save:
- **L0/L1 node** (2-4 chunks a side): the density grid per chunk (`build_terrain_ext` without caves/ravines, ~0.29 ms/chunk per worldgen PLAN), biome
  map, surface replacement (top/filler, sand/gravel, mycelium), water to sea level, ice/snow by the population's freeze rule (temperature + height, no
  Random), approximated trees and structures (PLAN section 4, L7/L8).
- **L2+ node**: heights only at the voxel spacing (`corner_tops_cols` 1 column per voxel column; it returns `None` for configs whose density reads its
  surroundings (rivers, regions, interior, blend, Beta regions, wide shaping): fall back to `corner_tops` per chunk), biome at that spacing, surface
  rules by depth, canopy as leaf-tinted top voxels. The mip rule (`mc_lod::mip`) is not run on Seed: a level-L node is generated at level L, so coarse
  distant land never pays for L0.
- Each emitted section: `source = Seed`, `stamp = hash(config sha, ENGINE_VERSION, sampler version, Deep hash)` (u32, the existing field).

**2.4 Determinism.** Same crate, same functions as the server's `ChunkSource`; no clock, no thread-dependent state (per-worker generator instances,
noise caches only memoize). Client and server builds ship together (COMPAT); a `GenInfo` whose engine/sampler version differs from the client's disables
client seed gen for that world (debug line + log once), and the client falls back to 2.8 if allowed, else to received chunks. Tests pin it (slice S2).

**2.5 Real overrides Seed.** The client store keeps a per-chunk `real` bit (index next to the region's key list). Real writes always win and set it;
Seed writes skip chunk columns whose bit is set (`commit_l0`'s per-column merge already keeps the rest of a section, `lod_vox.rs:169`). Coarse nodes:
a Seed node over an area that has Real columns is merged as `Mixed` with the Real mips (existing mip of both sources). The `client-built` cache is no
longer wiped per session (`lod_client.rs:198-202`): Real columns stay (their versions can still be refreshed by `Dirty` when the server serves LOD);
Seed sections are keyed by stamp, so another world on the same address cannot show stale terrain (the folder key becomes `<world_uid>` from `Caps` or
`seed^config sha` when there is no LOD service). Player edits come from received chunks and from the server's change deltas (2.10).

**2.6 Pull model, CPU budget.** The view already lists the nodes it needs (`LodDraw::asks`, used for the server at `lod_client.rs:299`). A
`SeedSource` answers the same asks with the same `RemoteItem`s (`Section` + `ColumnEnd`) through `LodIngest::submit_remote`, so the cache, the draw
side and `node_landed` are unchanged. Workers: `lod_seed_threads` (client; 0 = auto (default): logical cores / 4, at least 1, at most 6; manual
1..16; user 2026-11-11), below-normal priority, nearest-first with epochs (`farfield.rs`), paused above the fill gate (`fill_gate.rs`) and for 3 s
after a join or dimension change (real chunks first). The frame thread only moves finished items (no generation on it).

**2.7 Disk cache.** Seed sections live in the world's LOD cache (`lodcache/<server>/<world>/`, `lod_cache_mb`), keyed by stamp: a new stamp runs
`purge_stale_seed(current)` on a worker and the view re-asks the purged nodes; a 2nd visit costs reads, no generation.

**2.8 Server-built LOD stays opt-in.** `lod-server-cache` (explored land from region files) keeps its default (off). New for weak clients: client
toggle `lod_server_builds` ("Let the server build distant terrain", default **off**) asks with `Hello.flags`; the server answers only when
`lod-server-seedgen` (server, default **off**) is on, then runs the same `Sampler` on its LOD threads under the existing brake and per-player caps
(`lod_service.rs` limits) and sends Seed sections. Single player: not offered (same machine).

**2.9 Height, the Deep, presets, blending.**
- 512 / -128 bounds: from `GenInfo`; tall density rows only where stone is possible (`rows_for`, as the generator); sections cover the bounds already.
- **The Deep (y < 0):** not generated for LOD in v1 (under bedrock, invisible from the surface): sections below 0 come from Real data only. Slice S7
  adds Deep columns (`deep_gen::DeepGen::column`) only while the player is below 0. LOD never removes or thins the Deep's dust / fog (user rule).
- Presets (PRESETS-2 layers, stamps, volcano, Teton, mesa, Dover) and Beta 1.7.3: the same generator code; stamps arrive as blobs; costs measured per
  preset (S6) since several take the `corner_tops` fallback.
- **Blending:** a column within `MAX_BLEND_BLOCKS` (96, `mc-core/src/blend.rs:27`) of a frontier border chunk needs that chunk's `BlendSummary`
  (`blend.rs:45`: height, water, top block per column). The client derives summaries from Real L0 data it holds; for border chunks it never received
  it asks `GenWant` for the server's summaries (built once from disk and kept in `worldgen/blend/`, `blend.rs:629`), at most N per second, by
  region. Until a summary arrives the column is generated unblended and flagged `provisional` (re-generated when it lands). Nether: none; End: L13.

**2.10 Player changes: server change deltas (user Q1 2026-11-11: light on the server, but players see structures and builds).**
- **Generated content is free.** Worldgen is deterministic, so villages, temples, witch huts and Studio structures (from the shipped packs) come from
  each client's sampler (S6: the structure starts are pure seed maths; village pieces need ground heights, which the sampler has). Strongholds and
  mineshafts are underground (buried sections are never drawn): skipped. Only *changes after generation* need the server.
- **Detecting a change, without hunting call sites.** When a chunk is first saved after population the server stores a 16x16 *generation signature*
  in its NBT (`MCRS.LodSig`: per column the heightmap top + its block class, 768 B, from the heightmap the chunk already has). At every later save the
  signature is compared (256 reads, ~2 us); natural churn is one class (grass/dirt/mycelium/farmland, water/ice, snow layer/air, crops by age). A
  difference sets `MCRS.LodMod` and makes a delta; a chunk that returns to its signature drops its delta (the client falls back to Seed). Fire, creepers,
  endermen count like players (they change what is seen). Underground-only edits change nothing (correct: the LOD is surface only).
- **Building the delta when the chunk is saved anyway.** The chunk is in memory: the tick/save thread takes a `ChunkSnapshot` (a few memcpys, ~10 us,
  `lod_vox.rs:100`); a LOD worker voxelizes the non-buried rows of that one column (L0 only, no mips: the client mips them as Real) and appends them
  to `<world>/lod/delta/r.X.Z.lodd` (header: per chunk version u32 + offset; append + periodic compaction). No region read, no generation, no mips.
- **Cost (measure in S8):** tick thread ~10 us per *modified* saved chunk (unmodified: ~2 us compare); worker ~0.3-0.6 ms per modified chunk (the
  2.3 ms/chunk of the full import, `lod-server-cache.md`, includes region reads, decompression and mips, none of which happen here); disk ~1-3 KB per
  modified chunk (10 000 built-on chunks ~20-30 MB, ~1 % of their region files).
- **Serving.** Client: `DeltaIndex(region)` for regions in LOD range, with the hash of the index it holds -> `Same` or the index (only modified
  chunks, 6 B each); then `DeltaWant` for chunks whose version differs. Served from the delta files on the `lod-send` threads under the existing per-player
  caps and the brake (`lod_service.rs`); nothing is generated on the server. Client caches deltas as Real columns (2.5) with their versions.
- **Staleness.** A new delta while a client holds that region is announced by the batched `Dirty` (L9 mechanism, every 40 ticks); otherwise the
  index hash is checked when the region re-enters range or on join. A chunk deleted / reset by the owner (region file trimmed, chunk regenerated):
  the delta entry is dropped when its region file's mtime changes and the chunk is gone or has a new signature. A worldgen change keeps deltas (Real).
- **Fallback.** Feature off, an old world or a server without it: clients show Seed + the chunks they receive. Chunks saved before the feature have
  no signature: they get one at their next save, and are counted modified when `InhabitedTime` > 30 min (players spent time there) - a one-time delta
  per such chunk. Owners who want all old builds at once run the existing `lod-server-cache` import once (opt-in, ~2.3 ms a chunk). A lost delta
  folder is harmless (Seed shows until the chunk is saved again).

## 3. Settings (registry rows in `crates/mc-settings`; defaults proposed, the user decides)

| key | side | kind | default | apply |
|---|---|---|---|---|
| `lod_seed` | client | toggle (follows `lod`) | on | live |
| `lod_seed_threads` | client | slider Auto, 1..16 | Auto (cores / 4, 1..6) | live |
| `lod_server_builds` | client | toggle | off | reconnect |
| `lod-share-worldgen` | server (+ SP n/a) | toggle (seed, worldgen, packs) | true (user) | restart |
| `lod-deltas` | server (+ SP n/a: the client reads its save) | toggle | true (cost 2.10) | restart |
| `lod-server-seedgen` | server | toggle | false | restart |

## 4. Slices (builder lane; tests of their own; `preland.py --quick` on the VM)

| id | what | tests | size |
|---|---|---|---|
| S1 | `mc_core::lod_seed::Sampler` L0/L1 + L2+ (terrain, biomes, surface, water, ice/snow), stamp; overworld 1.6.4 + WG configs | L0 Seed surface == voxelize(generated chunk with caves/population off) on 8 seeds x {vanilla, amplified-like config, tall 512}, tolerance 0; L2 heights == `corner_tops` at the corners; never creates a `Chunk` (counter), never opens a region file | L |
| S2 | Determinism harness: same `GenInfo` -> byte-identical sections on 1/2/8 workers and in any request order; client vs server sampler hash equal | section hash table per (seed, config, node) checked into tests (no golden files) | S |
| S3 | `GenInfo` / `GenWant` / `GenBlob` in `lod_channel` v2, server send (+ publish re-send), client blob cache by sha; COMPAT bump; SP reads the save directly | round trips, fragments, unknown version ignored, a 5 MiB config only fetched once, `lod-share-worldgen=false` sends nothing | M |
| S4 | Client `SeedSource`: asks -> workers -> `submit_remote`; real-bit override; stamp purge; no per-session wipe; thread priority, pauses, epochs | Real arriving after Seed replaces it (and never the reverse); purge on stamp change; moving away drops queued nodes; the frame thread does no generation (timer) | M |
| S5 | Measurements, `mc-core/examples/lod_seed_bench.rs` on the VM | see section 5 | S |
| S6 | Presets, Beta 1.7.3, blending (summaries from Real L0, `GenWant` summaries, `provisional`), approximated trees + temples/villages (PLAN L7/L8 now client-side) | per preset: Seed L0 == generated surface; a blended band matches the generated blend within the tolerance of the WG blend tests | L |
| S7 | Server-built opt-in (`lod_server_builds` + `lod-server-seedgen`), the Deep below 0 while the player is there | server sends Seed only with both on; brake stops it; Deep columns == `DeepGen::column` | M |
| S8 | Change deltas (2.10): `MCRS.LodSig` / `LodMod`, snapshot at save, delta files, `DeltaIndex` / `DeltaWant`, Dirty, InhabitedTime fallback | place a block -> one delta, client shows it; grass->dirt makes none; revert drops it; trimmed region drops it; tick-thread us per save measured | M |

Order: S1 -> S2 -> S3 -> S4 (first visible: unexplored land on a dedicated server) -> S5 -> S6 (structures) -> S8 (builds) -> S7.

## 5. Measurements (S5; VM numbers; PC fps only as a check)

- **CPU ms per column** (one chunk column) per level: L0 exact (target <= 0.45 ms; worldgen PLAN puts terrain 0.29 + biomes/surface 0.11), L2
  (target <= 0.08 ms), L4 (<= 0.02 ms); for vanilla, Teton, volcano, Beta region, a 512-high world.
- **Fill time** of an empty cache to 80 and 128 chunks radius (about 20 100 / 51 500 chunk columns, most of them at L2+) with 1 / 2 / 4 workers:
  targets 80 -> <= 10 s and 128 -> <= 25 s on 2 workers; plus the time to the first visible ring (<= 2 s).
- **Memory:** RSS added by the workers (generator instances, queues) target <= 64 MB on 2 workers; disk of the Seed cache for 80 / 128 radius.
- **Client frame cost:** frame-thread ms per tick with seed gen on (< 0.1 ms); fps at render distance 12/16/24/32, seed gen on vs off (PC).
- **Server:** 0 seed work; `GenInfo` + blob bytes per join; delta cost per saved chunk (tick us, worker ms) and delta disk per 1 000 modified chunks.

## 6. User answers (2026-11-11)

Q1 explored land: client seed + server change deltas (2.10), no server-built LOD by default. Q2 share seed + worldgen + content packs by default,
owners can turn it off. Q3 seed threads scale with the CPU (Auto = cores / 4, at least 1, at most 6).
