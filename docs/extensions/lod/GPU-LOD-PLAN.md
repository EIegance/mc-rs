# GPU LOD plan - the performance side of distant terrain (QUEUE `LOD`, 2026-11-10)

User 2026-11-10: a Voxy-style, GPU-driven LOD renderer, "heavy on the GPU like Voxy", that still runs on weak integrated GPUs (memory `target-weak-igpu`;
a shared GPU micro-bench will pick quality tiers). Vulkan only (GL keeps no LOD). Docs only. Inputs: `PLAN.md` (sections 5, 8, 13), `LOOK-PLAN.md` (user
decisions), `docs/decisions/pending/{lod-l3,lod-l4,lod-g1,lod-g6,lod-ring,lod-server-cache,gp8-mesh-shader}.md`, `docs/extensions/perf/{GPU-PLAN,CLIENT-PLAN-2}.md`,
`crates/render-vk/src/lod/{mod,cull,gpu}.rs`, `shaders/{lod,lod_cull}.wgsl`, `crates/client/src/{lod_render,lod_draw,lod_client,lod_remote}.rs`,
`crates/mc-lod/src/{mesh,select,mip}.rs`, `crates/mc-server/src/lod_service.rs`. LOOK-IMPL.md (the look planner's) did not exist when this was written:
section 5 states the contract both plans keep; re-read it when it lands.

## 1. What runs today, and what it costs (facts, with the code that does it)

**Data path.** Region files / client chunks -> `mc_core::lod_ingest` (voxelize, mip, zstd) -> `lodcache/` (`mc_lod::store`) -> or, from a server with
`lod-server-cache`, `MCRS|Lod` column nodes (`lod_service.rs`: 50 KB and 16 sections a tick a player, 4.5 KB a surface section, buried sections not sent)
-> `LodView` (`lod_render.rs`) plans on the `lod-plan` worker when the camera moved 16 blocks (`REPLAN_BLOCKS`, line 30): `mc_lod::select` leaves at
`lod_quality` px **plus every ancestor** (the pyramid, +14..26 % sections, `lod-l4.md` 4) -> 2 `lod-mesh` workers (`JobPool::new("lod-mesh", 2)`, line 161)
mesh 32^3 sections into 8-byte quads (`mesh.rs` lines 8-9) -> the frame thread hands at most **6 meshes and 1 MiB a tick** to the renderer
(`MAX_UPLOADS`, `MAX_UPLOAD_BYTES`, lines 26-28; `LodView::update` runs from `draw_tick` once a tick, `game/remote.rs` 1503).

**Renderer** (`render-vk/src/lod`). Quads live in host-visible arenas (`MemoryLocation::CpuToGpu`, `mod.rs` 681; 8/16/32 MiB, budget 256 MiB solid + 64 MiB
water, line 58), written in place. A 16-word section table (`cull.rs` 34: `MAX_SECTIONS` 32768) and a 32 K ready-node hash (`NODE_CAP`, probes up to 512).
Per layer and frame: `cs_cull` (one thread per **table slot**: frustum, range, cover exemption, quadtree walk over its ancestors with hash probes, face mask
G6), `cs_scan`, `cs_scatter` -> one `vkCmdDrawIndirectCount` per arena; LOD-G1 two-phase occlusion by **box raster** against the live depth (fixed
~0.07 ms for phase 2, boxes over 1 % of the screen skipped). Draws are **instanced: 6 vertices per instance, one instance per quad** (`mod.rs` 777
`VertexInputRate::INSTANCE`, `cull.rs` 13-19), so the vertex shader runs 6 times a quad and every quad is its own tiny instance.
Fragment (`lod.wgsl` `fs_main`): cover-mask bit from the uniform and `discard` (154-162), three dependent storage reads `faces -> tiles -> tints` (166-168,
193), one `textureLoad` + mix to the tile average (183-186), the alpha-test `discard` on the whole opaque layer (199-203), lightmap, fog. Every opaque LOD
fragment can discard, so no LOD pipeline gets early depth writes.

**Measured** (RTX 4060 Ti; no iGPU exists to measure, user CLIENT-PLAN-2 D1 = no captures):

| what | number | source |
|---|---|---|
| CPU record of both layers, 80 chunks | 0.04 ms, flat in the section count | `lod-l4.md` |
| frame-thread LOD tick | 113-209 us a tick | `lod-server-cache.md` |
| LOD pass GPU, RD 16-32 at 1080p | 0.32-0.40 ms (`g_lod`); 4K proxy unchanged in share | `gp8-mesh-shader.md`, `lod-ring.md` |
| LOD pass with G1, 80 chunks (harness) | 0.42 -> 0.28 ms; sections drawn 33 %, vertices 28 % | `lod-g1.md` |
| G6 face culling | vertices 55 % of all faces | `lod-g6.md` |
| resident, 80 chunks, Balanced 2 px | 8233 sections, 46.2 MB quads; table 1 MB + staging 4 MB + hash 1.3 MB + pass buffers 5 MB + G1 4 MB a slot | `lod-l4.md` |
| upload ceiling | 120 sections/s, 20 MB/s: a cold 80-chunk fill needs >= 69 s on uploads alone | `lod_render.rs` 26-28 |

**Scaling with distance** (the screen-size rule makes every level a ring of constant size; my arithmetic from `select`'s rule, 2 px, L0 to 815 blocks):
column nodes ~2.8 k at 80 chunks, ~3.9 k at 128, ~5.4 k at 256 (x1.9 of 80); at Fine (1 px) and 256 chunks ~15.4 k nodes, ~40 k sections with the
pyramid: over `MAX_SECTIONS` and `NODE_CAP`. Distance is cheap (logarithmic); Detail px is the expensive knob (quadratic).

**Where the weak-iGPU frame would go (estimates).** UHD 620 / Vega 8 class, 1080p, 80 chunks: fragments ~0.8-1.2 M a frame (LOD band ~40 % of the
screen, overdraw ~1.5) at ~0.5-1 Gfrag/s for this shader -> **1.2-2.4 ms**; vertices: instancing with 6-vertex instances packs SIMD lanes badly on
Intel/AMD (one instance rarely shares a wave) -> the vertex stage may cost as much as the fragments; the box raster's fixed phase-2 cost grows on
small GPUs; the LOOK work adds up to +0.8 ms (LOOK-PLAN 3). Without changes the 4 ms target (PLAN 8) is at risk at 80 chunks and lost at 128+.

## 2. Voxy, what we take (ideas only)

Licence (checked 2026-11-10, `LICENSE.md` of MCRcortex/voxy): "Copyright 2025 MCRcortex. All rights reserved. Do not redistribute." Nobody reads its source
while writing ours (PLAN 0); only public descriptions: Modrinth page (OpenGL 4.6 required, "light-weight low overhead", converts terrain as you explore,
world import), DeepWiki's summary (a GPU hierarchical traverser doing frustum + HiZ culling over a node tree, an async node manager, five levels,
compute shaders required). Ideas we adopt, in our own design: (1) **the node tree lives on the GPU and is traversed top-down every frame**, so the cost
follows what is visible, not what is resident; (2) **occlusion per node against a depth pyramid**, so a hidden mountain side never reaches the vertex
stage; (3) **the traversal asks for data**: a node that wants finer children it does not have writes a request the CPU reads back (visibility-driven
streaming); (4) **one geometry heap and a few multi-draw-indirect calls**; (5) a GPU memory budget with eviction of unseen nodes. Meshing on the CPU stays
(as GP-7 and `lod-l4.md` G2 argue: on an iGPU a compute mesher moves work from idle CPU cores to the busy GPU). Mesh shaders: no (GP-8 NO-GO: the target
iGPUs lack `VK_EXT_mesh_shader`). Further references (ideas, public papers): Haar & Aaltonen, "GPU-Driven Rendering Pipelines" (SIGGRAPH 2015, two-phase
occlusion with a pyramid); Wihlidal, "Optimizing the Graphics Pipeline with Compute" (GDC 2016); AMD FidelityFX SPD (MIT; single-pass downsampler idea).

## 3. Target design

**3.1 Geometry: one heap, pulled quads.** The 8-byte quad stays exactly as `mesh.rs` defines it. Quads of every section go into one device-local heap
per layer group (sub-allocated with `terrain::alloc::RangeAlloc`, max 2 GiB a buffer): on UMA devices and discrete ones with a large host-visible
device-local heap (ReBAR) written in place (GP-6); otherwise through the staging ring with `vkCmdCopyBuffer` (today's `CpuToGpu` arenas silently land in
system memory on a discrete card without ReBAR once the 256 MB BAR is full: the vertex stage then reads over PCIe). The heap is a storage buffer; no vertex
input. Draws are **indexed, not instanced**: a static index buffer `[0,1,2,0,2,3] + 4q` for 65536 quads (1.5 MB), each command
`indexCount = 6 * quads, firstIndex = 0, vertexOffset = 4 * first quad, firstInstance = table slot`; the vertex shader reads `quad = vertex_index >> 2`,
`corner = vertex_index & 3` and the section from `instance_index`. 4 shader runs a quad (post-transform cache) instead of 6, and the hardware packs
vertices of many quads per wave. Per-quad lookups (`faces`, `tiles`, tint kind) move to the vertex stage as flat varyings (4 corners share them, the
fragment loses two dependent loads). Needs `drawIndirectFirstInstance` (all target iGPUs have it); otherwise the CPU path.

**3.2 Parts and pipelines.** A section's quads are stored as parts, each sorted by face (G6 keeps working): **opaque**, **cut-out** (leaves, glass:
alpha test / LOOK T2 hashed alpha), **water**, **skirts** (LOOK T7c, 6 per-side runs). Pipelines: `opaque-clean` (no discard at all: early-Z, the bulk
of the far terrain), `opaque-edge` (sections whose box touches the cover window's fade band or that are fading in: dither discard), `cut-out`
(discard; A2C with MSAA), `water` (blended, back faces culled per LOOK T6). One `vkCmdDrawIndexedIndirectCount` per pipeline: 4-5 draws a frame, no
arena split. `cs_cull` classifies each section into its pipeline (box vs cover window + band, birth stamp vs fade time).

**3.3 Section table v2** (slot-indexed, `MAX_SECTIONS` 65536, 32 words = 128 B, 8 MiB): origin (3), level | flags (cut-out, skirts, pinned, fading) | birth
stamp, node index, per part `first` + face starts (u16 offsets packed two a word; a part over 65535 quads clears its face-cull flag), skirt side counts,
last frame drawn, and a slot index into **side buffers** (one allocator for per-section extras the look needs: LOOK T3 occupancy, anything later). The
GPU copy stays CPU-staged (dirty slots only) as today.

**3.4 Node tree on the GPU.** Column nodes stay the unit (the store, `MCRS|Lod`, the cover's "ready" rule and `lod_remote` all speak column nodes).
Node record 8 words (64 K nodes, 2 MiB): key (level, x, z), first child (4 contiguous) or none, section list (first, count into a slot-list buffer),
y-range of its non-empty sections (tight boxes for tall worlds), state (resident, children-resident mask, requested, pinned), last visible frame.
Roots = the coarsest level (L5, 1024 blocks) inside `lod_distance`, an array the CPU keeps. The CPU owns allocation and links (it uploads node
deltas like table deltas); the GPU only reads the tree and writes visibility stamps and requests.

**3.5 Traversal, culling and LOD selection (per frame, compute).**
1. `cs_nodes`, one dispatch per level from L5 down (`vkCmdDispatchIndirect` from the previous level's queue count; ping-pong queues): test the node box
   (y-range) against the frustum, the range and the cover (wholly covered = drop); screen error `2^L * focal / d > quality px` -> wants refining. If it
   wants refining and all children are resident -> push the children; if a child is missing -> append a **request** (node, error as priority; at most
   256 a frame) and draw the node itself; else emit its sections. Occlusion: the node box against the depth pyramid of phase 1 (below). Cost follows the
   visible nodes (a few thousand), not the slots, and the hash probes go.
2. `cs_cull` (today's, fed by the emitted list instead of all slots): per section frustum, face mask, pyramid test, pipeline class, distance bin, count;
   `cs_scan`; `cs_scatter` writes the indexed commands.
3. **Two-phase occlusion with a true pyramid** (closes `lod-g1.md`'s open item): phase 1 draws what was visible last frame; a compute builds the
   min-depth pyramid (reverse-Z: the far side is the conservative one) from the depth after the real terrain and phase 1, MSAA resolved by min over
   samples; phase 2 tests the rest at the mip where the box covers 2 x 2 texels (O(1) a node / section, large boxes included, unlike the box raster's
   1 % limit) and draws the survivors. The box raster stays as the fallback where depth cannot be `SAMPLED`. Auto-off controller: when phase 2 hides
   under 10 % for 2 s the pyramid is skipped (re-tried every 2 s).
4. **Water order**: distance bins on a log scale (64 bins, finest near the camera) instead of 20-block bins at 80 chunks / 64 at 256.

**3.6 Streaming (visibility-driven, client-paced).** The request ring (one host-readable buffer per frame slot) is read when its frame's fence has
signalled (the GP-0 8-frame-late pattern; never a wait). The CPU merges requests with a **base set** it still plans itself: the coarse levels L3..L5
over the whole distance (pinned: the never-a-hole guarantee) and a prefetch disc of the finest wanted level around the camera (so turning around is not
blurry; radius = 1.25 x the L0 ring). Requests go to the cache, or `lod_remote` `Want` (its in-flight cap stays the pacing), then to the mesh workers,
nearest error first, dropped when stale (Studio's epochs). Uploads are paced **per frame by bytes and a CPU-time budget** (tier table) instead of 6 a tick;
the mesh workers follow the core count (CLIENT-PLAN-2 THREAD-BUDGET). Fade-in (LOOK T7b): a node whose children just became resident keeps drawing for
0.5 s while the children dither in (both emitted, complementary threshold from the birth stamp).

**3.7 Memory budget and eviction.** Every resident byte counts against the tier's budget (quads + side buffers + table + nodes). Every 30 frames the CPU
reads the nodes' last-visible stamps (256 KB, frame-late); over 90 % of the budget it evicts the finest nodes not visible for 5 s, then those farthest,
never a pinned node, never one whose parent is missing (pyramid property), never a node the ring's cover counts as ready (`lod-ring.md`: a column given to
the LOD must stay drawable). If the base set alone exceeds the budget the effective Detail px steps coarser (logged, `LodStats`).

**3.8 Tiers.** The shared GPU micro-bench (not designed here) must give LOD: a fill score (ms of a full-screen pass with one texture fetch and three storage
reads at 1080p), a small-quad vertex score (ms of N pulled quads), a compute score (one dispatch over 64 K items), heap sizes (device-local, host-visible
device-local, UMA flag) and features (`drawIndirectCount`, `drawIndirectFirstInstance`, `fragmentStoresAndAtomics`, `pipelineStatisticsQuery`). Without
the bench: device type + vendor + VRAM decide (integrated -> Low/Medium, discrete by VRAM).

| tier | typical GPUs | LOD GPU ms at 1080p (budget) | resident budget | default distance | Detail | uploads a frame |
|---|---|---|---|---|---|---|
| Low | UHD 620/630, Vega 3-8 (Ryzen 2000-4000), GTX 750 | <= 3.0 | 128 MB | 48 chunks | Fast (4 px) | 0.5 MB, 0.3 ms CPU |
| Medium | Iris Xe 80-96 EU, Vega 7-8 (5000), 680M, GTX 1050 | <= 2.5 | 256 MB | 80 | 3 px | 1 MB, 0.5 ms |
| High | 780M, Arc iGPU, GTX 1650/1660, RX 6500 | <= 2.0 | 512 MB | 128 | Balanced (2 px) | 2 MB, 0.5 ms |
| Ultra | RTX 3060+, RX 6700+, RTX 4060 Ti | <= 1.5 | 1536 MB | 256 | Balanced (Fine selectable) | 4 MB, 0.5 ms |

The LOOK work fits inside these numbers (LOOK-PLAN 3: an over-budget look piece drops to "Fast" only). The user's own distance / Detail always win over
the tier (the tier sets the defaults); an optional controller (decision 2) moves Detail between the tier's bounds by `g_lod` medians with hysteresis.

## 4. Fallbacks

- No `drawIndirectCount`: the L3 CPU path (exists), switched to pulled quads (`vkCmdDrawIndexed` per run) so both paths share one shader.
- No `drawIndirectFirstInstance`: the CPU path. No `fragmentStoresAndAtomics`: pyramid only (it needs none); no `SAMPLED` depth in a mode: box raster.
- Request feedback broken or off (`MC_LOD_CPU_PLAN=1`): today's CPU plan + per-slot walk stays until LG-6 has run a build cycle, then goes.
- Out of device memory on an allocation: evict, raise Detail px, keep drawing the pinned base (`dropped_uploads` counts it), never a crash.
- No pipeline statistics: the counters read 0 and the gates use ms only. GL: no LOD (decided).

## 5. Contract with the look work (LOOK-PLAN / LOOK-IMPL)

- The 8-byte quad (`mesh.rs` lines 8-9) is the look plan's: this plan reads only position, size and face, passes every other bit through, claims no bit.
  When LK-4's tint clipmap takes the biome out of the merge key, word 1's biome byte is free: it is LOOK-IMPL's to assign.
- This plan owns the grouping of quads (parts, face order) and the section table; the mesher change for parts (cut-out, skirts) lands once, in LG-2,
  built to LK-3's and LK-7's needs. Per-section data the look needs (T3 occupancy, ~4.9 KB a section: 80 MB at 16 k sections) goes into the side-buffer
  allocator and the budget; suggestion to LOOK-IMPL: store it as 4 x 4 x 4 bricks with a mask of the bricks that touch a face (est. 0.7-1 KB a section).
- Fade band, fade-in and hashed alpha discard only in the `opaque-edge` / `cut-out` pipelines; the look's fragment code is shared by all (one WGSL
  module, pipeline constants select the discards).
- `lod.wgsl` is touched by both plans: one builder at a time; LG-1 lands before LK-2 (the vertex stage changes first, the texturing on top of it).

## 6. Slices (builder, Vulkan; feature lane: own tests + `preland.py --quick` on the VM; GPU numbers by `gpu_gate.py` on the PC GPU)

Gates for every slice: lossless slices = 0 differing pixels in `lod_shots` / `render-vk tests/lod.rs` replays (8 poses, 32 and 80 chunks, both paths);
`gpu_gate.py` A/B interleaved, 3 rounds, medians of `g_lod` at 1080p **and** `--proxy 4k`, `lod_distance` 32 / 80 / 128 / 256 with RD 12 / 16 / 32
(`perf-bench-high-rd`); hardware-independent counters from LG-0 (vertex / fragment / compute invocations) on the RTX and in headless lavapipe tests on the
VM; `load_hitch_bench.py` with `lod` on for streaming slices (frame p99 / max while filling); a LOD line in the flight recorder.

| id | what | size | measure / accept |
|---|---|---|---|
| LG-0 | Rig: pipeline-statistics queries per LOD pass into `LodStats` + frame-log columns (`lod_vs`, `lod_fs`, `lod_cs`, resident MB, uploads, requests); a LOD line a second in `flight.rs`; `lod_fill` scenario (cold cache, time until nothing pending); baseline table at the four distances | S | counters equal on CPU and GPU paths; baseline committed to `docs/decisions/pending/lod-gpu.md` |
| LG-1 | Pulled quads: storage-buffer quads, shared quad index buffer, indexed indirect, slot via `firstInstance`; per-quad table lookups in the vertex stage; CPU path the same shader | S-M | 0 differing pixels; `lod_vs` = 4/6 of before; `g_lod` A/B (RTX may show little: the iGPU gain is an estimate, the counters are the proof) |
| LG-2 | Parts and pipelines: mesher emits opaque / cut-out / water (+ empty skirt part), table v2, `opaque-clean` without discard, `opaque-edge`, cut-out; one draw per pipeline | M | 0 differing pixels; `lod_fs` down (early-Z), `g_lod` A/B; mesh unit tests (parts, face order) |
| LG-3 | One device-local heap a layer group: in place on UMA / ReBAR, staging elsewhere; deferred frees as today; budget accounting | M | 0 differing pixels; memory type logged; upload ms per frame; validation layer 0 errors |
| LG-4 | Streaming pace: uploads per frame by bytes + CPU ms (tier), mesh workers by core count, priority by screen error, stale drops | S-M | `lod_fill` time at 80 chunks: target < 10 s on the PC (today >= 69 s by the cap); hitch bench p99 unchanged |
| LG-5 | Depth pyramid + two-phase test (node and section boxes), auto-off controller; box raster as fallback | M | 0 differing pixels over pans; sections drawn vs G1 in hills; `g_lod` at 80 / 256 chunks; MSAA and render-scale modes |
| LG-6 | GPU node tree: node buffer, per-level traversal, request ring + readback, base set + prefetch, visibility stamps, eviction to budget; CPU plan kept behind `MC_LOD_CPU_PLAN=1` | L | no-hole property test (random cameras, unready / evicted nodes, as `tests/lod.rs` does today); picture equal to the CPU plan when everything is resident; resident MB in a valley scene; `lod_cs` flat in resident count |
| LG-7 | Tiers and budgets: tier from the bench (or the fallback rule), defaults, caps raised (`MAX_SECTIONS` / nodes 64 K), optional Detail controller, registry rows per decisions | M | tier unit tests (bench numbers -> tier); 256-chunk Ultra run on the RTX within 1.5 ms; Low settings at `--proxy 4k` |
| LG-8 | Later, only if LG-0..7 numbers ask: impostor tops past L4 (G7), async compute on discrete GPUs (G5), GPU mesher for discrete (G2) | M-L each | each its own A/B; none for iGPUs |

**Order.** LG-0 beside LK-0 (both rigs; different files) -> LK-1 -> **LG-1** (before LK-2: vertex stage first) -> LK-2, LK-3 -> **LG-2** (parts for LK-3's
cut-out and LK-7's skirts) -> LG-3 and LG-5 beside LK-4..LK-6 (Rust side and the cull shader, not `lod.wgsl`) -> LG-4 -> **LG-6** before LK-7 (fade and
skirts sit on the new traversal) -> LK-7 -> LG-7 -> LK-8. Two working agents at most (`pace-two-agents`). Lossless slices (LG-1..LG-5) default on with no
registry row, an `MC_LOD_*` variable for A/B, as G1 / G6 did.

## 7. Risks

- **The main iGPU gains cannot be measured here** (no iGPU, user D1 = no captures). The RTX may show little for LG-1 / LG-2; counters prove the work
  removed, `--proxy 4k` shows the fragment side only. Lossless slices land on counters; anything that changes the look waits for the user's shots.
- **Request latency**: visibility-driven refinement shows a coarser level for a few frames after a fast turn (readback 3-8 frames + mesh). The prefetch
  disc and the fade hide it near; past it the coarse level is what the LOD already shows today while loading.
- **Readback stalls**: never wait on a fence for requests or stamps (frame-late reads only); a missed frame just repeats its requests.
- **Eviction vs the ring's "ready"**: a column the real renderer handed over must never become unready by eviction (pin rule, test).
- **Caps at 256 chunks / Fine**: 40 k sections; the 64 K caps cover it, budgets bite first on Low/Medium.
- **Depth pyramid in every scope** (MSAA, render scale, TAAU): one more image a mode; the box raster stays as the fallback.
- **Drivers**: lavapipe crashed on an inlined probe loop (`lod-l4.md`); per-level indirect dispatches are a new pattern there: headless tests run on the VM
  from LG-6's first commit.
- **Shared heap fragmentation** at 1.5 GB: the range allocator compacts nothing; arenas of 256 MB with per-arena draws come back if it shows.
- **Server load**: request-driven asks are smaller and more frequent; `lod_remote`'s in-flight cap and the server's per-tick budget stay the pace.

## 8. Decisions for the user (recommendation first)

1. **Defaults by GPU tier:** (a) the micro-bench's tier sets Terrain Distance and Detail on first start (your changes stick) (b) one default for all (80, Balanced).
2. **Adaptive Detail:** (a) off: the tier's Detail stays fixed (no look changes while playing) (b) on: Detail moves within the tier to hold the GPU budget.
3. **Ultra distance default:** (a) 256 chunks (Voxy-like reach; ~1.9x the sections of 80) (b) 128.
4. **Memory budget:** (a) automatic per tier, shown on the F3 screen (b) a "Distant Terrain Memory" slider.
5. **Streaming:** (a) load what the GPU sees (hidden valleys stay coarse; less memory and bandwidth) (b) by distance only (today).
6. **GPU meshing:** (a) not now; revisit only if `lod_fill` stays CPU-bound on discrete GPUs after LG-4 (b) build it for discrete GPUs.

## Sources (ideas only)

[Voxy repository and licence](https://github.com/MCRcortex/voxy), [Voxy on Modrinth](https://modrinth.com/mod/voxy), [DeepWiki summary of Voxy](https://deepwiki.com/MCRcortex/voxy)
(rate-limited during this research: class names only, from search results); Haar & Aaltonen 2015; Wihlidal 2016; AMD FidelityFX SPD (MIT).

## 9. User decisions (2026-11-10)

1. Defaults by GPU tier: **the micro-bench tier sets Terrain Distance and Detail on first start** (player changes stick).
3. Ultra distance default: **128 chunks** (not 256).
5. Streaming: **load what the GPU sees**.
2, 4, 6: not asked yet - take the recommendations (adaptive detail off; automatic memory budget per tier on F3; no GPU meshing now)
   unless measurements say otherwise.
Note: graphics features are off by default (user); LOD itself keeps its existing setting default.
