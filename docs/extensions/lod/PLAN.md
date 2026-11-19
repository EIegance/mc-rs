# LOD - distant terrain (plan, 2026-11-03)

User roadmap 2026-11-03 (QUEUE `LOD`): "LOD rendering that draws primarily on Voxy's methods and implementation, while incorporating useful features
from Distant Horizons ... especially Voxy's visual style. Server settings should let us set the maximum LOD render distance for clients; for now 80.
VoxySeedGen and VoxyServer to keep server storage use low and prevent large numbers of Voxy-loaded chunks from unloaded or unexplored areas from being
hard-loaded onto the server ... future world- and structure-generation changes [must not be] overridden in chunks loaded exclusively by Voxy. Highly
performant, beautiful looking, and low server and storage use."

Status: **L1 done** (branch worktree-agent-a5719c610e1d2835f, `crates/mc-lod` + the client rows, decisions in `docs/decisions/pending/lod-l1.md`); **L2 done** (branch worktree-agent-a10b86281c3cd776b: `mc-core/src/lod_vox.rs` voxelizer, `lod_ingest.rs` workers + save import, `client/src/lod_client.rs` single-player wiring; decisions in `docs/decisions/pending/lod-l2.md`); **L3 done** (branch worktree-agent-ace6d986092e8cc84: `mc-lod` mesh + select, `render-vk/src/lod/` pass + `shaders/lod.wgsl`, client `lod_render` / `lod_tables` / `lod_draw`; decisions in `docs/decisions/pending/lod-l3.md`; the GPU-driven selection / indirect draws stay L4); L4 next; **L5 first slice (LOD-SERVER-CACHE, branch worktree-agent-adcc47d4bf8291ff1, `docs/decisions/pending/lod-server-cache.md`): the server's `<world>/lod/` store from the region files + `MCRS|Lod` v1 (column nodes, surface only, Dirty notices), property `lod-server-cache` (default off), COMPAT 26; seed LOD and distant players are not in it**. Extension behind settings (rule 3); our client + server only (no vanilla compatibility). Section 13 holds the user's answers (they override section 12).

## 0. References and licences (ideas only - no code, shaders or data copied from any of them)

| project | licence (checked 2026-11-03) | what we take (ideas) |
|---|---|---|
| Voxy (MCRcortex/voxy) | "All rights reserved, do not redistribute" | the core design and look, from its public descriptions; nobody reads its source while writing ours |
| VoxySeedGen (Modrinth) | All Rights Reserved | the idea: LOD data straight from seed maths, never real chunks; ~330k chunks/s claimed; caves/ores skipped |
| voxyserver (poosmacker) | GPLv3 | server voxelizes chunks on load, revoxelizes dirty sections every 40 ticks, spiral send, per-player sections/tick cap |
| voxy-server-side-neoforge | MIT | client asks only for missing/outdated columns; real server data beats predicted (seed) voxels; prediction to 4096 blocks |
| RenderDistantPlayers | MIT | players drawn beyond the tracking range, threshold setting |
| Smooth-Skies (Codeberg) | LGPL-3.0 | fog without the hard cut at high distances, void darkness only near the world bottom, clear-sky option |
| Distant Horizons | LGPL-3.0 | fade between LOD and real chunks, far / height fog, generation modes, multiplayer LOD sync with rate limits |

All re-implemented from the behaviour described in READMEs / mod pages and our own design. The repo stays private (rule), but we still copy nothing.

## 1. What each does, and what we take

**Voxy (the base).** Voxel LOD: the world is stored as cubic sections of 32^3 voxels at levels 0..4 (level L: one voxel = 2^L blocks, a section
covers 32 * 2^L blocks). A voxel is one id packing block state + biome + light. Level L+1 is a mip of level L: each 2x2x2 group keeps one
*representative* block (non-air first, then by opacity / priority), not an average colour. Sections are compressed (zstd) in a key-value store. Data is
ingested from every chunk the client sees (plus save import). Meshing on the CPU into packed quads (one small record per face run); rendering is
GPU-driven: a node tree over all levels is traversed on the GPU, each node picked by its projected screen size, culled (frustum + hierarchical-Z
occlusion), drawn by multi-draw-indirect (mesh shaders where available). **Look:** real block textures on every LOD face (not flat colours), vanilla
face shading and light, so the distance looks like Minecraft, just coarser; no outline/noise effects.

**Distant Horizons (complements).** Column data (vertical runs per column) in a quadtree of detail levels, flat-colour blocks (optional noise texture).
Useful features we take: (1) smooth transition with real chunks (overdraw prevention + dithered fade-in), (2) far fog with its own start/end, height
fog and a fog curve, (3) generation modes (pre-existing only / surface / features), (4) multiplayer sync from a server with bandwidth limits and a
client cache that only asks for changed data, (5) LOD data refreshed when real chunks change. Not taken: flat colours, column format, SSAO (later
option at most), its own lighting engine.

**Our combination.** Voxy's data model, mips, textured look and GPU-driven pipeline; DH's transition, fog, generation tiers and multiplayer
behaviour; VoxySeedGen's seed-only generation; VoxyServer's dirty tracking and send caps; RenderDistantPlayers; Smooth-Skies as an option.

## 2. Our base (what we reuse)

- **render-vk terrain** (VK9-VK11, D4 "VulkanMod's design shaped for LOD"): regions of 8x8 columns, sub-allocated arenas, staging ring, section table
  with a `lod` field, GPU frustum culling + indirect count draws (`terrain/gpucull.rs`), two-phase GPU occlusion (`terrain/occlude.rs`), reverse-Z
  depth with far precision (`terrain/pass.rs`). LOD gets its own pass beside it (section 5), sharing the depth buffer and the occlusion flags.
- **Far ring** (SRV-RD, `docs/decisions/pending/far-ring.md`): `max-lod-render-distance` (server.properties, 0..80, default 0), channel `MCRS|Far`,
  `mc_core::far_read::FarReader` (region files, read-only, never a `World` chunk, never generated), the tick-time `Brake`. The LOD server reuses the
  reader, the brake and the property.
- **World Studio far field** (ST-VK / ST-REGEN): `OverworldGenerator::corner_tops(_cols)` gives exact terrain heights at the 4-block density corners
  without filling a chunk; `world-studio/src/farfield.rs` runs tiles nearest-first on a pool with epochs. The seed generator (section 4) grows from it.
- **Worldgen extension:** gen stamp per chunk (config + engine version), frontier + blending (WG PLAN section 2), bands -128..512 (`Chunk::ext`),
  PRESETS-2 layers, Beta 1.7.3 generator. Every generator must expose the same "LOD sampler" (section 4).
- **PERF-STREAM / HZ-2:** client-paced sending (the client acks and asks by its mesh backlog), mesh workers with front submission, async distance sort.
  LOD streaming follows the same client-paced model.
- `mc_update::COMPAT` (10 on main): bumped once, by the slice that adds `MCRS|Lod` (L5).

## 3. Data model

**Voxel (u32):** `state` 16 bits (block id << 4 | meta; 1.6.4 ids < 4096) | `biome` 8 bits | `light` 8 bits (sky 4 | block 4). Air = 0. If backports
ever need more than 4096 ids, the format version bumps to a u64 voxel (Voxy-sized) - nothing else changes.

**Section:** 32^3 voxels at level L (0..5; L5 = 1024 blocks for the 80-chunk edge), key = (dim, L, x, y, z) packed in a u64. Vertical range follows
the world bounds (-128..512 = 20 L0 sections); only non-empty sections exist. A section carries: `source` (Real / Seed / Mixed), `stamp` (gen config
+ LOD engine version for Seed; save time for Real), `version` (u32 hash of content, for the client cache), and a 6-face "opaque edge" mask (meshing
neighbours, occlusion).

**Encoding on disk and wire:** palette (u16 entries) + bit-packed indices (0..12 bits), then zstd level 3 (add `zstd` crate; `flate2` is the fallback
if the dependency is refused). Uniform sections (all air / all stone) are 6 bytes. Expected: 1-6 KB a surface section, 30-60 bytes underground.

**Mips (Voxy rule, our priority table):** a 2x2x2 group keeps the voxel that is visible from outside: prefer non-air, then opaque over translucent
over plants, then the most frequent, ties broken by position (deterministic). Light = max sky / max block of the group. Biome = most frequent.
Water keeps its surface: a group with water and air keeps water if any water voxel touches the group's top face (no "sinking" seas at distance).

**Server storage (low by design).**
- Real data L0 is never stored: it is voxelized on demand from the region files through `FarReader` (they already hold it).
- Real data L1+ mips of explored land are stored in `<world>/lod/<dim>/r.X.Z.lod` (one file per 32x32 region, sections appended, a header index), at
  most 1/7 of L0 - expected 3-6 % of the region files' size. A cache: deleting `lod/` rebuilds it in the background.
- Seed data is never written by default: generated on demand, kept in a RAM LRU (`lod-seed-cache-mb`, default 128). Optional disk cache (off).
- Budget `lod-store-mb` (default 1024): over it the least recently requested files are dropped (rebuildable).

**Client cache:** `<game dir>/lodcache/<server uid>/<world uid>/<dim>/` same file layout, LRU budget `lod_cache_mb` (default 2048). Keyed by the
server's world uid (sent in the hello), so two worlds of one server never mix. Each section stores its server `version`; at join the client asks with
the versions it has and gets "unchanged" (4 bytes) or the new data.

## 4. Generation from the seed (never real chunks)

**Rule:** a Seed section is computed from (seed, gen config, coordinates) only. It never creates a `Chunk`, never touches `World`, region files or the
chunk generator's caches, never marks anything as generated. So a worldgen change (new config version, PRESETS-2 layer, blending frontier) applies to
every unexplored area the next time its LOD is made; old Seed sections are thrown away when the stamp differs.

**LOD sampler** (a trait every generator implements: overworld 1.6.4, WG extension configs, Beta 1.7.3, PRESETS-2 layers):
- `heights(level, area)`: ground and surface heights per column at the level's spacing. L>=2 (4+ blocks a voxel): density at the 4-block corner
  columns only (`corner_tops_cols`, exact at the corners); L1: the same, interpolated like `build_terrain` does; L0: the full density column without
  caves (exact terrain, about a third of a chunk's generation cost).
- `biomes(area)`: the biome layer stack at the needed resolution (`~0.018 ms/chunk`).
- `surface(biome, depth)`: top / filler blocks (grass/dirt, sand/sandstone, snow on cold biomes, mycelium, gravel beaches), water to sea level (63)
  with ice in frozen biomes; Beta 1.7.3 uses its own rules.
- `vegetation(chunk)`: approximated, deterministic: per-biome tree count and kind from a hash of (seed, chunk), canopy blobs of leaves + a trunk at
  L0/L1, a leaf-coloured surface at L2+. Exact positions are impossible without world state (population draws depend on lakes, ores before trees),
  so LOD trees are "the right forest, not the same trees" until the chunk is explored (then Real data replaces them).
- `structures(area)`: from the structure position maths (`canSpawnStructureAtCoords` equivalents: villages, desert/jungle temples, witch huts; later
  the user's Studio structures). Temples as fixed templates; villages as their component boxes (houses, paths, farms) built from the start's Random
  without a world. Underground ones (mineshafts, strongholds) are skipped.
- Caves, ores, dungeons: skipped (not visible from the distance; underground stays stone). Ravines opening to the surface: skipped in v1.
- Nether: off (thick fog, ceiling). End: the island shape from the End density (cheap), later slice.

**Real overrides Seed.** Per L0 column the server knows whether the chunk exists in the save (region header bitmap, cached like `FarReader`). Real
column -> its sections come from the save (voxelized), Seed only where the save has nothing. Mips of mixed areas are `Mixed` and rebuilt when one
of their children changes source. When a chunk is first generated and saved, its column flips to Real and the covering sections (L0..L5) get new
versions -> clients in range get a dirty notice (section 6). Seed and Real meet at the same terrain (same generator) except decorations and edits;
with a changed worldgen config, Seed uses the new config **and the blending frontier** (WG PLAN 2) so the LOD of unexplored land matches what will
really be generated there, blend included.

**Who generates.** The server (dedicated or integrated), on worker threads (`lod-seed-threads`, default 2), nearest-first per client, dropping queued
work when the client moves away (Studio's epochs). The seed never leaves the server (clients can not derive ore / slime positions). Target: >= 5000
L2 columns/s a thread (Studio's corner path), >= 400 L0 columns/s a thread.

## 5. Client: rendering

**Pipeline** (`crates/render-vk/src/lod/`, Vulkan only; GL keeps the far ring only):
1. **Mesher** (client mesh workers): per section, faces between a voxel and a non-opaque neighbour (neighbour sections via the edge masks), merged
   greedily along one axis per face direction when state, light and tint match. Output: **8-byte quads** - x, y, z (5 bits each), width, height
   (5 bits each), face (3), texture/state (16), light (8), tint index (6+). Expected 1-3 k quads a surface section.
2. **Arenas:** one LOD arena per level group, the same allocator as `terrain/alloc.rs`; the vertex shader pulls quads (vertex index -> corner), a
   shared index buffer.
3. **(Built in L4, see `docs/decisions/pending/lod-l4.md`: a ready-node hash instead of a node tree, a resident pyramid, one compute walk per section.)** **Node tree + selection on the GPU:** a node per section of every level; a compute pass walks the tree from the top level and picks, per area, the
   finest level whose voxel stays under `lod_quality` pixels on screen (default 2 px at 1080p) and that is resident; otherwise the coarser parent
   (never a hole). Frustum + hierarchical-Z test against the previous frame's depth (re-use `occlude.rs`'s seen flags), writes indirect commands +
   counts, `vkCmdDrawIndexedIndirectCount`. CPU work a frame: upload deltas only.
4. **Look (Voxy style):** every face samples the block's own texture from the game atlas, world-space tiled (one texture repeat per block, so a merged
   quad of 6 blocks shows 6 tiles), mip level chosen by the voxel size; vanilla face shading (top 1.0, N/S 0.8, E/W 0.6, bottom 0.5), the lightmap
   from sky/block light, biome tint for grass/leaves/water from the biome colour maps; water in the translucent pass (one layer, depth-faded);
   plants (tall grass, flowers) dropped at L>=1, kept as a tinted top at L0. Animated textures (water, lava) use their current frame.
5. **Order in the frame:** after the opaque terrain, before translucent terrain; LOD water with the translucent pass. Shares the depth buffer
   (reverse-Z already has the precision for 1280+ blocks).

**Transition with real chunks (DH's idea, Voxy's precision).**
- A **cover mask** (R8 texture, one texel per chunk column in a 161x161 window round the camera) marks columns the real renderer draws (in render
  distance and all their sections meshed + uploaded). LOD fragments over a covered column are discarded; nodes wholly inside covered land are not
  drawn at all. No overlap, no hole, no z-fighting; a column turns uncovered when its real chunk unloads.
- **Fade (option, default on):** a newly arrived or refined node dithers in over 0.5 s (no pop).
- **Client ingest:** every real chunk the client holds is voxelized into the local cache when it unloads or after 30 s of no edits (Voxy's ingest),
  so the LOD of places you have seen is exact and current even without the server (and the server gets fewer requests).

**Far ring.** Recommended (Q3): keep it as the exact band between view distance and render distance (real data, full meshes) and start the LOD at the
render distance; the cap `max-lod-render-distance` limits both. Alternative: the LOD replaces the ring (L0 everywhere past the view distance).

**Fog and sky.**
- LOD on: vanilla fog of the real chunks moves out to the LOD distance (`fog_far` = LOD distance; P8-5 already feeds it from one value), so the
  real-chunk edge is not fogged. Fog curve choice `lod_fog`: Far (linear from 75 % to 100 % of the LOD distance, default), Vanilla-scaled, Off.
  1.6.4's fog colour / sky blend depends on the render-distance option (`updateFogColor`); LOD keeps that term on the user's render distance setting,
  so the sky colour is unchanged.
- **Smooth Skies** (Smooth-Skies idea, default off, one toggle + sub-options): a smooth exponential fog fall-off instead of the linear cut, the sky
  void darkness only within 16 blocks of the world bottom (matters for -128 worlds), a "clear skies" variant (no fog-coloured horizon band).

**Distant players (RenderDistantPlayers idea).** The server sends, at 4 Hz, the players outside the viewer's entity tracking range but inside its LOD
distance: entity id, name, x/y/z (fixed point), yaw, flags (sneaking, riding). The client draws them with the normal player model and skin (no
armour / held item past 128 blocks), interpolated between updates; name tags off by default past the tracking range. Sneaking players are never sent
(vanilla hides their names through walls). Server switch `lod-distant-players`, client switch `lod_distant_players`.

## 6. Server: protocol, rate limits, invalidation

**Channel `MCRS|Lod` v1** (`mc_net::lod`, COMPAT + 1):
- C->S `Hello { lod_distance, cache_world_uid }`; S->C `Caps { max_distance, world_uid, seed_gen_on, levels, protocol }` (the client clamps).
- C->S `Want { batch of (key, have_version) }`, nearest / most visible first, at most `in_flight` (default 64) outstanding; the client paces by its
  mesh backlog (HZ-2 model).
- S->C `Sections { batch of (key, version, source, bytes) }` and `Same { keys }`; `Dirty { keys }` notices (batched, every 2 s); `Players { list }`.
- Server-pushed sections never arrive unasked (except `Dirty` notices); the client decides what it needs.

**Rate limits:** per player `lod-player-kbps` (default 1024 kB/s while filling, client-paced), all players `lod-total-kbps` (default 8192), sections a
tick per player <= 16, the far ring's `Brake` (tick mean > 38 ms stops new LOD work). All reads, voxelizing, mipping, seed generation and compression
run on LOD worker threads; the tick thread only routes packets (target < 0.1 ms a tick).

**Max distance:** `max-lod-render-distance` stays the one property (0..80, chunks; the user's "80"). Q1 decides the default (80 recommended) and Q8
whether the cap grows past 80 later (the format allows 256+).

**Invalidation.**
- Loaded chunks: a block change marks the L0 section dirty (a bit set per section, VoxyServer's model); every 40 ticks the dirty sections are
  revoxelized from the in-memory chunk (copied on the tick thread, a 16x16x16 array copy) and their mips rebuilt up the levels; clients whose LOD
  window holds them (and whose real view does not) get `Dirty`.
- Saves: a chunk saved for the first time flips its column to Real (section 4).
- Worldgen config change: Seed sections with the old stamp are invalid; `Caps` carries the stamp, the client drops Seed sections of other stamps.
- Server storage files are a cache: wrong / old format -> rebuilt.

**Integrated server:** the same code, `max` = the client's LOD distance, seed generation on, storage under the save's `lod/`.

## 7. Settings (proposed `crates/mc-settings` registry rows)

| key | side | kind | default | where | apply |
|---|---|---|---|---|---|
| `lod` | client | toggle "Distant Terrain" | **off** (user 2026-11-04; Vulkan only) | Video > Distant Terrain | live |
| `lod_distance` | client | slider 16..80 chunks (clamped by the server) | 80 | Video > Distant Terrain | live |
| `lod_quality` | client | choice Fast 4 px / Balanced 2 px / Fine 1 px | Balanced | Video > Distant Terrain | live |
| `lod_fade` | client | toggle | on | Video > Distant Terrain | live |
| `lod_fog` | client | choice Far / Vanilla-scaled / Off | Far | Video > Distant Terrain | live |
| `smooth_skies` | removed 2026-11-19: always on (user), no setting; `MC_SMOOTH_SKIES=0` is a debug switch only | - | - | - |
| `lod_distant_players` | client | toggle | on | Video > Distant Terrain | live |
| `lod_cache_mb` | client | slider 256..16384 | 2048 | Performance > Distant Terrain | live |
| `max-lod-render-distance` | server | slider 0..80 (existing row) | 80 (was 0) | Server | restart |
| `lod-seed-generation` | server | toggle | true | Server | restart |
| `lod-seed-threads` | server | slider 1..8 | 2 | Server (advanced) | restart |
| `lod-player-kbps` / `lod-total-kbps` | server | sliders | 1024 / 8192 | Server (advanced) | restart |
| `lod-store-mb` / `lod-seed-cache-mb` | server | sliders | 1024 / 128 | Server (advanced) | restart |
| `lod-distant-players` | server | toggle | true | Server | restart |

With `lod` off the client lists no `MCRS|Lod` channel and nothing changes (the far ring stays as today). Vanilla text in the UI (extension rule);
hint text as the existing rows do. Server Manager gets the server rows through the registry (`prop_tree.rs`: "advanced" for the tuning ones).

## 8. Performance targets and tests

Targets at `lod_distance` 80, render distance 12, 1080p, Balanced:
- **GPU:** LOD pass <= 1.5 ms on the RTX 4060 Ti, <= 4 ms on a weak iGPU (gate on GPU ms, `target-weak-igpu`); selection compute <= 0.2 ms.
- **CPU (client):** frame thread <= 0.3 ms a frame for LOD (uploads only); meshing on workers, never inline; no frame > 4 ms caused by LOD arrivals
  (`load_hitch_bench.py` flight + tp with LOD on).
- **Memory:** GPU <= 256 MB of LOD quads, client RAM <= 300 MB at 80 chunks (~1-2 k resident sections: about 180 L0 + 300 L1 + 300 L2 + 100 L3 at
  Balanced, more in hilly / tall worlds).
- **Bandwidth:** join fill <= 8 MB for a full 80-chunk window (about 4 MB expected), <= 20 kB/s steady when walking, ~0 on rejoin (cache hits).
- **Server:** tick thread < 0.1 ms a tick for LOD; storage <= 6 % of the region files; 0 bytes for Seed areas; seed fill of one client's window
  < 10 s on 2 threads.

**Tests (feature lane: own behaviour, no oracle):**
- `mc-lod` unit: codec round trip, palette widths, mip rule (water surface, plants, ties deterministic), keys, version hash stability.
- Voxelizer: a chunk -> L0 equals the blocks; bands -128..512; mips of a known pattern.
- Seed generator: heights at corners == `build_terrain` (as Studio's test), L0 Seed surface == real generated chunk's surface without population on
  sampled seeds (tolerance 0), **never creates a `Chunk` / writes the save** (the far ring's test pattern), stamp change invalidates.
- Real overrides Seed: generate + save a chunk -> its column Real, versions bumped, `Dirty` sent once.
- Protocol: codec, `Same` for matching versions, rate limits honoured, brake, off = no channel / no threads.
- Renderer: headless (`render-vk/headless.rs`) images of fixed LOD scenes with the cover mask (no hole, no overlap at the real/LOD seam);
  screenshots for the user (`graphics-crossroads-screenshots`): LOD off / on, Balanced / Fine, fog choices, Smooth Skies.
- Benches: `tools/scripts/lod_bench.py` (extends `far_ring_probe.py`): fill time, bytes, server tick mean/p99, client GPU ms, frame p99 at render
  distance 12/16/24/32 with LOD 80 (`perf-bench-high-rd`).

## 9. Slices (S < 1 day of agent work, M 1-3, L more)

| id | what | size | needs |
|---|---|---|---|
| L1 (done) | `crates/mc-lod`: voxel, section, keys, palette + zstd codec, mip rule, file store with index + LRU budget; unit tests | M | - |
| L2 (done) | Voxelizer (Chunk incl. bands -> L0, mips up) + client ingest into `lodcache/` (singleplayer works with no server part) | M | L1 |
| L3 (done) | render-vk `lod/`: mesher (8-byte quads, greedy), arenas, CPU node selection first, textured Voxy look, cover mask; draws L2's data | L | L2 |
| L4 (done, partly) | GPU-driven pass: hierarchy walk (level selection over a resident pyramid, per frame) + frustum + range in compute, distance-binned compaction, `vkCmdDrawIndirectCount` per arena, section table + sub-allocated arenas (CPU record ~0.01 ms at any section count); eased fog switch; `lod` default OFF (user 2026-11-04). **Not done:** HZ occlusion (no depth pyramid in render-vk), fade-in, `lod_fog` / `lod_fade` reading; see `docs/decisions/pending/lod-l4.md` (also G1-G7: further GPU offload) | M | L3 |
| L5 | `MCRS|Lod` v1 + server LOD service: Real data from `FarReader` (L0 on demand, L1+ stored), client cache with versions, rate limits, brake, COMPAT bump, integrated server | L | L2 |
| L6 | Seed LOD sampler, overworld 1.6.4 + WG configs: heights / biomes / surface / water / ice-snow; stamp; Real overrides Seed; never-a-chunk test | L | L5 |
| L7 | Seed vegetation approximations (trees by biome, canopy blobs), Beta 1.7.3 + PRESETS-2 samplers, blending frontier in Seed | M | L6 |
| L8 | Seed structures: temples (templates), villages (component boxes), Studio structures hook | M | L6 |
| L9 | Invalidation: dirty sections in loaded chunks every 40 ticks, `Dirty` notices, first-save flip, config-change drop | M | L5 |
| L10 | Distant players (`Players` message, interpolation, settings) | M | L5 |
| L11 | Smooth Skies option (smooth fog curve, void darkness near the bottom, clear skies) | S-M | L4 |
| L12 | Perf pass: `lod_bench.py`, weak-iGPU run, mesh-shader path where available (M4 of CLIENT_PERF_VULKAN), tuning of quality px and budgets | M | L4, L6 |
| L13 | End dimension sampler; Server Manager rows + docs; Studio far field reads the same sampler (one code path) | S-M | L6 |

Order: L1 -> L2 -> L3 -> L4 (singleplayer LOD of explored land, visible to the user early) | L5 in parallel after L2 -> L6 -> L9 -> L7/L8/L10 ->
L11 -> L12 -> L13. Builders (Sonnet) for L1, L2, L9-L11, L13; Opus-specced briefs for L3-L6 (renderer and generator contracts).

## 10. Risks

- Seed/Real seams where worldgen changed and blending is not cheap at LOD: L7 adds the frontier; until then a visible step at the explored edge.
- Tree approximations differ from the real forest (by design until explored); a "LOD trees: off" fallback (leaf-tinted ground) is one flag.
- Texture sampling of merged quads at distance shimmers: mip per level + world-space tiling; anisotropy from the AF work if needed.
- Tall worlds (512) double vertical sections in mountains: budgets measured on PRESETS-2 Teton / volcano, not only plains.
- GL renderer: no LOD (far ring only). Weak iGPUs without `drawIndirectCount`: CPU selection path from L3 stays as the fallback.

## 11. Decisions made in this plan (change freely)

Voxel u32 (not Voxy's 64-bit) since 1.6.4 states fit in 16 bits; server never stores L0 (region files have it); seed never sent to clients; seed
LODs never on server disk by default; LOD is Vulkan-only; one property `max-lod-render-distance` caps the ring and the LOD.

## 12. Questions for the user (recommended option first)

1. **Server default for `max-lod-render-distance`:** (a) 80 on new and existing servers (b) 80 on new servers only, existing keep 0 (c) 0, owner turns it on.
2. **Client default:** (a) `lod` on, distance 80 (b) on, 48 (c) off until switched on.
3. **Far ring:** (a) keep it as the exact band up to render distance, LOD beyond (b) LOD replaces it everywhere past the view distance (c) keep both independent.
4. **Who makes seed LODs:** (a) the server only, the seed stays secret (b) also the client in singleplayer / LAN (faster, same code) (c) the client everywhere (send the seed).
5. **LOD trees and structures in unexplored land:** (a) approximated trees + temples/villages (b) trees only (c) terrain only, no vegetation.
6. **Look:** (a) Voxy style, real block textures (b) DH style, flat average colours (cheaper) (c) both, a choice setting.
7. **Distant players:** (a) on, no name tags past tracking range (b) on with name tags (c) off by default.
8. **Max distance later:** (a) keep 80 for now, raise after the perf pass (b) allow up to 256 from the start (c) 80 is final.
9. **Smooth Skies default:** (a) off, as you said (b) on with LOD only.
10. **First milestone:** (a) singleplayer LOD of explored land (L1-L4) first, then server + seed (b) server + seed generation first, rendering after.

## 13. User answers (2026-11-03)
1. Server `max-lod-render-distance`: 0 by default, the owner enables it.
2. Client `lod`: on, distance 80 (capped by the server). **Overridden 2026-11-04 (user): "LODs are off by default" - `lod` defaults to off; distance stays 80, `smooth_skies` stays on and follows `lod`.**
3. Far ring: "whichever has the best performance to visual ratio" - coordinator: start with (a) far ring as the exact band up to render distance, LOD beyond; L-slice benchmarks (GPU ms + screenshots at 32/48/80) decide whether LOD should replace it; record the result.
4. Seed LODs: clients may generate them ("I have no issues with clients having world seed") - take the load off the server and cache LODs locally on the client. So: the server sends the seed (and the worldgen preset/config) to clients with LOD on; clients generate seed LODs locally (singleplayer, LAN and dedicated) and cache them on disk per server+world+generator version; the server only serves LODs of explored (real) chunks. Bump COMPAT for the new packet.
5. Unexplored land: approximated trees + temples/villages.
6. Look: Voxy style with real block textures ("voxy often even has better performance than DH with real textures"); a flat-colour DH-style option only later if it proves better.
7. Distant players: on, no name tags past the normal tracking range.
8. Max distance: build for up to 256 chunks, default 80.
9. Smooth Skies: ON together with LOD by default, can be toggled off.
10. First milestone: coordinator's call - singleplayer LOD of explored land first (L1-L4, visible results fast), then client seed generation + cache, then the server LOD protocol.
