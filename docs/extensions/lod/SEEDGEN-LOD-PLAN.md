# Client-side seed LOD (plan, 2026-11-11)

User 2026-11-11: "LOD's for the most part are done entirely on the client side, even when on a dedicated server using Seedgen. The server building LOD's
is meant to exclusively be an optimization for specific users on a weak system ... Everyone is to bear the load on their system." This replaces the
"who generates" paragraph of `PLAN.md` section 4 (server generates, seed stays secret) and slots L6-L8 there: the sampler content of section 4 (heights,
biomes, surface, approximated trees, structures, caves/ores skipped) stays; it now runs on each client. Extension, behind settings (rule 3); our client
and server only.

## 1. What the LOD builds from today (main at f8556f718)

There is **no seed path**: nothing produces `Source::Seed` sections. Every section is `Source::Real`, from chunks.

| case | source of the sections | code |
|---|---|---|
| single player | (a) chunks the client holds, voxelized after a quiet time; (b) an import of the save's region files around the player (radius = LOD distance + 32) | `client/src/game/remote.rs:1424-1432` -> `LodClient::start` (`client/src/lod_client.rs:159`); tick `lod_client.rs:392-427` (`submit_chunks` :410, `plan_import` :416); voxelizer `mc-core/src/lod_vox.rs:149`, written as `Source::Real` `lod_vox.rs:199` |
| server with `lod-server-cache=true` | the server's `<world>/lod/` store, built from its region files (`FarReader`, never generates), sent over `MCRS\|Lod`; the client ingests nothing of its own | `remote.rs:1434-1457` (Hello, `Caps`), `lod_client.rs:194-237` (`live = false`), `lod_client.rs:255-310` (`Items` -> `submit_remote`, `Want` pacing), `client/src/lod_remote.rs`; server `mc-server/src/lod_service.rs:1-15` |
| server without it (the default: `lod-server-cache` false, `mc-settings/src/registry.rs:1331`) | after `CAPS_WAIT` (4 s, `lod_remote.rs:16`) the client voxelizes only the chunks it receives (view distance + far ring); the cache `lodcache/<server>/client-built` is **wiped every session** | `remote.rs:1458-1467`, `lod_client.rs:198-202`, chunk hook `remote.rs:2375` |

Unexplored land therefore has no LOD at all. What exists for seed work but is unused by LOD: `Source::Seed` + `stamp` in the format
(`mc-lod/src/section.rs:12`), `LodStore::purge_stale_seed` (`mc-lod/src/store.rs:444`), mips that mix sources (`mc-lod/src/mip.rs:384`), the Studio far
field's corner heights (`mc-core/src/overworld.rs:480` `corner_tops`, `:524` `corner_tops_cols`; used only by `world-studio/src/farfield.rs:53`).
**What the client lacks to generate:** the seed (vanilla login has none; `MCRS|Lod` `Caps` is `world_uid, max_distance, top_level` only,
`mc-net/src/lod_channel.rs:13`); the world's own worldgen store (`mc-worldgen-config/src/store.rs:95`: active config + version number, biome registry,
stamps, frontier). `MCRS|Content` already ships content packs, and a pack may carry `worldgen/config.json`, `biomes.json`, stamps
(`mc-content/src/pack.rs:35-40`), but a world whose config came from a preset, the Studio or an older version is not covered, and the active version,
frontier and seed never are. World bounds (512 / -128) do reach the client (`mc-net/src/proto2.rs:29`).

## 2. Design

**2.1 Who does what.** Default: each client generates the LOD of every column it has no real data for, with the world's own generator code, on its
own CPU. Real data overrides it: chunks the client receives (and, on a server with `lod-server-cache` on, the server's Real columns of explored land).
The server sends one small description of the generator (2.2) and nothing else for unexplored land. Server-built seed LOD exists only as an opt-in for
weak clients (2.8). Single player and LAN host: the client reads the save itself (no packet).

**2.2 `GenInfo` (server -> client, `MCRS|Lod` v2, COMPAT bump).** Sent after `Caps` when the property `lod-share-worldgen` is on (server, default
**true**, user 2026-11-03 Q4 "no issues with clients having world seed"; it only matters once the owner sets `max-lod-render-distance` > 0):
`seed i64, generator type, engine version (mc-worldgen-config ENGINE_VERSION), sampler version, world bounds, active version number,
config sha256, biome registry sha256, stamp sha256 list, frontier sha256 (or none), Deep config hash`. Large parts go by hash: the client asks only for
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
`seed^config sha` when there is no LOD service). Player edits arrive as chunks -> Real -> override; areas explored by others but never received by this
client stay Seed (no builds) unless the server has `lod-server-cache` on (2.8 open question Q1).

**2.6 Pull model, CPU budget.** The view already lists the nodes it needs (`LodDraw::asks`, used for the server at `lod_client.rs:299`). A
`SeedSource` answers the same asks with the same `RemoteItem`s (`Section` + `ColumnEnd`) through `LodIngest::submit_remote`, so the cache, the draw
side and `node_landed` are unchanged. Workers: `lod_seed_threads` (client, 1..8, default 2), below-normal thread priority, nearest-first with epochs
(drop queued nodes the player moved away from, as `farfield.rs`), paused while the chunk mesh backlog is above the fill gate (`fill_gate.rs`) and for
the first 3 s after a join or dimension change (real chunks first). The frame thread only moves finished items (no generation on it).

**2.7 Disk cache.** Seed sections live in the world's normal LOD cache (`lodcache/<server>/<world>/`, budget `lod_cache_mb`). Key = stamp: a new
`GenInfo` stamp runs `purge_stale_seed(current)` on a worker, and the view re-asks the purged nodes. A cache hit costs a read; a 2nd visit to a
server costs no generation.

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

## 3. Settings (registry rows in `crates/mc-settings`; defaults proposed, the user decides)

| key | side | kind | default | apply |
|---|---|---|---|---|
| `lod_seed` | client | toggle (follows `lod`) | on | live |
| `lod_seed_threads` | client | slider 1..8 | 2 | live |
| `lod_server_builds` | client | toggle | off | reconnect |
| `lod-share-worldgen` | server (+ SP n/a) | toggle | true | restart |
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

Order: S1 -> S2 -> S3 -> S4 (first visible: unexplored land at distance on a dedicated server) -> S5 -> S6 -> S7.

## 5. Measurements (S5; VM numbers; PC fps only as a check)

- **CPU ms per column** (one chunk column) per level: L0 exact (target <= 0.45 ms; worldgen PLAN puts terrain 0.29 + biomes/surface 0.11), L2
  (target <= 0.08 ms), L4 (<= 0.02 ms); for vanilla, Teton, volcano, Beta region, a 512-high world.
- **Fill time** of an empty cache to 80 and 128 chunks radius (about 20 100 / 51 500 chunk columns, most of them at L2+) with 1 / 2 / 4 workers:
  targets 80 -> <= 10 s and 128 -> <= 25 s on 2 workers; plus the time to the first visible ring (<= 2 s).
- **Memory:** RSS added by the workers (generator instances, queues) target <= 64 MB on 2 workers; disk of the Seed cache for 80 / 128 radius.
- **Client frame cost:** frame-thread ms per tick with seed gen running (target < 0.1 ms), and fps at render distance 12 / 16 / 24 / 32 with seed gen
  on vs off on the PC (user's bench format).
- **Server:** with defaults, 0 seed work and only `GenInfo` + blob bytes per join (report the bytes).

## 6. Open questions for the user (recommendation first)

Q1. Explored land the client never received, on a server without `lod-server-cache`: (a) Seed terrain until seen (no player builds), as the user's
"client bears the load" suggests (b) turn `lod-server-cache` on by default for explored land only. Q2. `lod-share-worldgen` default: (a) true
(b) false, owner opts in. Q3. `lod_seed_threads` default: (a) 2 (b) cores / 4.
