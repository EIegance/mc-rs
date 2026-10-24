# Sodium's techniques, rebuilt for 1.6.4 and our Vulkan renderer (research + plan)

Architect, 2026-10-21. Research and plan only: nothing here is built yet. The plan starts **after the Vulkan renderer is fully
native** (`docs/CLIENT_PERF_VULKAN.md` 6.1a: the emulator counter reads ~0 in normal play). Companion documents:
`docs/CLIENT_PERF_VULKAN.md` (sections 3, 6.1, 6.1a, 6.1b), `docs/PERF.md` (8.4, 10.1, 14, 16),
`docs/decisions/pending/vk9-native-terrain.md`, `vk10-indirect-octree.md`, `vk11-gpu-culling.md`, `vk0-research.md`, and VKDIFF
(commit 09bc6a4d, `vkdiff-vulkan-terrain-exact.md`, not on main yet).

**The user's rule for this plan (2026-10-21):** "Sodium done right is all invisible optimizations. The hard part is just
rewriting them for old Minecraft and Vulkan." So every Sodium technique is treated as lossless in intent. Where a literal
port would change the picture (because Sodium targets modern Minecraft, or because Sodium also fixes vanilla bugs on
purpose), this plan gives the **exact form**: which 1.6.4 behaviour the port must keep, and how a test proves the picture
did not change. Nothing here may change what the GL renderer draws (it stays the parity reference, 0.000 % in `screens.py`).

---

## 1. Executive summary

- **What Sodium is.** Sodium (CaffeineMC, JellySquid and others) replaces modern Minecraft's world renderer:
  - a terrain path built on multi-draw over large shared buffers;
  - a fast mesher (flat world snapshots, light and colour caches);
  - section culling by a visibility graph, run on a worker since 0.9;
  - many CPU fixes for entities, particles, text and animated textures.

  Since 0.9.0 (Minecraft 26.2, Mojang's experimental Vulkan backend) it also has Vulkan draw backends. They use
  `VK_EXT_multi_draw` where present, else `vkCmdDrawIndexedIndirect` from a mapped ring.
- **Where we already are.** Our native Vulkan terrain (VK9-VK11) already has most of Sodium's draw side, often in a more
  GPU-driven form than Sodium has:
  - region arenas with deferred frees;
  - a shared quad index buffer;
  - facing buckets ("block face culling");
  - indirect multi-draw;
  - an octree frustum;
  - compute culling with `DrawIndirectCount`.

  Draw submission costs 36-47 µs of CPU per frame at view 10-16 (VK11). Sodium's remaining value for us is in the other
  half of its work: **the mesher, the occlusion graph, the vertex size, and the small per-frame CPU savings**.
- **The five best opportunities**, ranked by gain for the effort:
  1. **Mesher rebuild (SOD-1..4).** Rebuild the mesher's inputs the Sodium way, with the 1.6.4 maths unchanged:
     - a flat world slice;
     - a light/AO input cache;
     - a biome-tint cache;
     - a fluid-height cache.

     Expected gain: 1.5-2.5x per section meshed, from Sodium's published 40-60 % meshing cut and our profile. Meshing is the
     largest client hot spot (30 % of a flying frame, PERF 8.4; 0.42-0.67 ms per frame on the main thread, PERF 16.6). The
     win shows in chunk loading, flying and 1 % lows. It helps **both renderers**: the mesh bytes are identical, so the GL
     call trace does not change.
  2. **Exact visibility-graph culling (SOD-6).** Build the graph from the meshes' own whole-cell opaque faces (C1's
     `FaceMasks`), not from a block table. The BFS walks outwards only, with no angle or ray heuristics. Expected gain:
     30-80 % fewer sections drawn underground and in mountains at view 16-32 (an estimate; SOD-0 measures it). It also feeds
     C1's entity dry-draw.
  3. **Exact vertex compression (SOD-5).** Per-section palettes of the exact `f32` values, which the shader fetches
     bit-exactly. The vertex shrinks from 28 bytes to 16-20 bytes: 30-43 % less terrain memory, upload and vertex bandwidth.
     This matters at view 32 and for LOD.
  4. **Animated-sprite visibility tracking (SOD-8).** Every sprite keeps ticking; a sprite is uploaded only when something
     drawn uses it. The gain is small with vanilla 16x textures and large with HD packs.
  5. **Mesh-ahead scheduling (SOD-12).** A cost estimator, a clone cache and per-thread scratch buffers, with vanilla's pick
     order untouched. Expected gain: smoother 1 % lows in chunk-load storms.
- **What we do not take literally:**
  - **Sodium's own look changes.** Its smooth-light rewrite fixes MC-148689 / MC-12558 / MC-138211, and it also adds smooth
    fluid light, smooth biome blending, the RGSS / texel-shrink sampling, chunk fade, and the sky skip under water.
  - **Its quad sorting inside sections.** 1.6.4 does not sort translucent quads inside a section.
  - **Its ray / angle occlusion heuristics.** They cannot be proven exact.

  For each, section 2 says what the exact port keeps instead.
- **Licence.**
  - Sodium is **PolyForm Shield 1.0.0** since 2024-04-06. It was LGPL-3.0 before, and Embeddium is an LGPL fork of
    Sodium 0.5.8.
  - We study the techniques and write our own code from that understanding. No Sodium code is copied into the repository
    (section 6).

---

## 2. The technique catalogue

Legend:
- *Lossless?*:
  - **yes**: Sodium's form changes no pixel.
  - **exact form**: Sodium's form changes pixels (it targets modern MC or fixes a bug), and the port given keeps the 1.6.4
    picture.
- *GL / VK*: where it can live.
  - **GL** means the default GL renderer may take it **only if its GL call trace stays identical** (`gltrace.py`), or as an
    opt-in perf-layer option whose pixels are 0.000 %. **GL-no** means GL keeps vanilla's way.
- *Done*: our status, with the file or doc.
- *Gain* is Sodium's published figure where there is one (sources in section 7); otherwise our estimate, marked "est.".
- *Effort*: S <= 1 porter day, M <= 3, L > 3.

### 2.1 Terrain: geometry, buffers and draws

| # | technique (Sodium source area) | lossless? | 1.6.4? | GL | VK | done here | gain | effort | parity risks and the exact form |
|---|---|---|---|---|---|---|---|---|---|
| T1 | **Region arenas**: one big buffer per region and pass, sub-allocated; 8 x 4 x 8 sections per region (`gpu/arena/*`, `render/chunk/region/RenderRegion`) | yes | yes (16^3 sections) | GL-no (display lists stay) | yes | **done** VK9: 8 x 8 x 16 regions, best-fit arena per layer, grow by GPU copy, deferred frees (`render-vk/src/terrain/{alloc,book,renderer}.rs`) | fewer binds; base of everything below | - | none (VK9 look gate) |
| T2 | **Defragmenting arena / pending copies** (`DefragmentingBufferArena`, `PendingBufferCopyCommand`) | yes | yes | GL-no | yes | partly: free-neighbour merge and grow, no compaction | memory at long sessions (est. 10-25 % arena slack) | S | none: offsets are moved by GPU copies before use; deferred by frames in flight |
| T3 | **Staging upload batching**: mapped staging ring, one upload batch per frame (`gpu/arena/staging/MappedStagingBuffer`) | yes | yes | GL-no | yes | **done** VK9 (staging per frame slot) | no stalls | - | none |
| T4 | **Shared quad index buffer** (`SharedQuadIndexBuffer`; 0.5.0: "up to 25 % less VRAM bandwidth") | yes | yes (all quads) | GL-no | yes | **done** VK9 (index order (0 1 2)(0 2 3) kept as the emulator's, VKDIFF item 5) | -25 % index memory (Sodium) | - | triangle split diagonal must stay GL's (`GL_QUADS` -> (0 1 2)(0 2 3)); kept |
| T5 | **Compact vertex** (`CompactChunkVertex`, 20 B: 3 x 20-bit positions over a 32-block range, 15-bit uv + a sign bit for an in-shader texel shrink, RGBA8 with AO pre-multiplied, light u8 x 2 + material + section id) | **exact form** | yes | GL-no | yes | **done 2026-10-23 (SOD-5)**: VK9 had 16 B (i16 pos, u16 uv), **VKDIFF went to 28 B `f32`** because quantised uv / positions moved texel edges (plants at 6.1333, sprite uvs like 0.125019535) | 0.5.1: "VRAM and bandwidth -20 %"; here -42 % vertex memory in real worlds | M | Sodium's quantisation and its uv shrink are not exact. **Exact form (SOD-5):** per-section **palettes of the distinct `f32` values** (x, y, z, u, v). The vertex stores u16 indices; the shader fetches the exact `f32` from a storage buffer (a fetch is bit-exact, `NoContraction` still holds for the matrix chain). The encoder decodes on the CPU and compares bits, and falls back to 28 B per section when a palette overflows. 16-20 B per vertex |
| T6 | **Quads bucketed by facing + "block face culling"** (`ModelQuadFacing`, `DefaultChunkRenderer.getVisibleFaces`; 0.5.0: "hugely improves GPU utilisation, biggest in foliage") | yes | yes | GL-no | yes | **done** VK10 (`vertex.rs` buckets, nearest plane per bucket, 0.05 margin; 42 % of quads skipped on the bench) | GPU vertex work -40-45 % (measured) | - | translucent layer never bucketed (blend order); kept |
| T7 | **Multi-draw**: one `glMultiDrawElementsBaseVertex` per region; on Vulkan `vkCmdDrawMultiIndexedEXT` (`VK_EXT_multi_draw`) else indirect from a mapped ring (`gpu/device/{batch,context}/VK*`) | yes | yes | GL-no (1.6.4's `glCallLists` per render origin is the reference) | yes | **done** VK10 (`draw.rs`), then VK11 count draws | Sodium 0.1: ">90 % less CPU overhead" for chunk rendering | - | none; `VK_EXT_multi_draw` only matters on GPUs without `drawIndirectCount` (rare at our baseline tier) |
| T8 | **Cached per-region command batches** (`region.getCachedBatch(pass)`, rebuilt only when the list changes) | yes | yes | GL-no | yes | superseded: VK11 builds the commands on the GPU | - | - | - |
| T9 | **Camera-relative region offsets in push constants** (region origin minus camera, in `float`) | **exact form** | yes | GL-no | yes | **done differently**: VKDIFF replays 1.6.4's `f32` chain `MV * T(group - camera) * T(section & 1023) * T(-8) * S(1.000001) * T(8)` | precision | - | Sodium's camera-relative sum rounds differently from 1.6.4's 1024-block render origins; keep VKDIFF's replay |
| T10 | **Render-pass consolidation**: solid + cutout + mipped cutout in one pass with per-quad alpha-cutoff bits (`terrain/material/*`, 0.5.0) | yes (it is 1.6.4's own layout) | 1.6.4 already has one opaque pass (layer 0) with `glAlphaFunc(GREATER, 0.1)` | - | yes | **done** (layer 0 = one pass) | - | - | the reverse (SOD-10) is the gain: see T11 |
| T11 | **Early-Z for solid quads**: draw quads whose texels are all opaque without `discard` | **exact form** | yes | GL-no | yes | not yet | GPU-bound scenes only: est. 5-15 % of terrain fragment time | S-M | Splitting solid and cutout into two draws reorders quads. With `LEQUAL`, equal-depth coplanar ties change: the grass side overlay sits on the dirt side, and its later draw must win. **Exact form (SOD-10):** a quad is "solid" only if its sprite rect is opaque in every animation frame (C1's `OpaqueMap`). Sections holding a coplanar overlapping pair in which a cutout quad precedes a solid one stay unsplit; the mesher detects such pairs. Proof: `MC_GFX_DIFF` random cameras + look gate |
| T12 | **Translucency sorting** (`translucent_sorting/**`: GFNI triggers, static topological sort, BSP trees, quad splitting; PR #2016, 0.7 quad splitting) | **exact form** | **no**: 1.6.4 never sorts translucent quads inside a section; sections are drawn in `sortedChunks` order (`DistanceChunkSorter`: **near to far**, re-sorted only after a 4-block move, the `(int)(... * 1024.0)` overflow included), grouped per 1024-block render origin (`renderChunks` / `chunkRenderers`) | - | yes (order only) | **done in exact form**: the mesher's quad order + the game's section order (VK9, VK10 runs per arena) | - | M (GPU part) | **Never port the sorting** (it would fix vanilla's water and ice look). The useful part for us is moving the blended pass to the GPU: VK11 left it on the CPU because the atomic append is unordered. **Exact form (SOD-7):** an ordered compaction (prefix sum over the game's list), so the GPU emits commands in vanilla's order. **Done (SOD-7, `sod7-gpu-translucent.md`):** `vk_gpu_translucent`, default on; a segment-wise ordered compaction, the depth-only twin ordered too |
| T13 | **Chunk fade-in** (0.9: `u_SectionTimeInfo`, `fadeFactor`) | no (a look feature) | - | GL-no | option | planned F1 (`chunk_fade=none` default) | - | - | default off (none), as planned |
| T14 | **Texel sampling**: `sampleNearest` with texel-centre snapping, RGSS super-sampling, uv shrink bias | no (look) | - | GL-no | option at most | not taken; F5 mipmaps off by default | - | - | 1.6.4 is plain `GL_NEAREST` with no mipmaps; keep it |

### 2.2 Terrain: culling

| # | technique | lossless? | 1.6.4? | GL | VK | done here | gain | effort | parity risks and the exact form |
|---|---|---|---|---|---|---|---|---|---|
| C1s | **Section frustum culling** (`SimpleFrustum`, region boxes) | yes | yes (1.6.4 tests each `RenderChunk` and re-tests visible ones 1/16 per frame: `cullChunks`) | GL: the vanilla flag only | yes | **done**: game flag (PERF 16.2 fix 1), VK10 octree on vertex bounds, VK11 compute | VK11: terrain CPU 152 -> 47 µs at view 16 | - | culling must stay at or within the GPU clip (0.25 block margin), as VK10 / VK11 prove |
| C2s | **Visibility-graph occlusion culling**: BFS over sections through the 6 x 6 face-connectivity sets, outward directions only (`render/chunk/occlusion/OcclusionCuller`, `VisibilityEncoding`; 0.5.0: "25-45 % faster, long-standing bugs fixed") | **exact form** | **no**: 1.6.4 has no visibility graph. Its only occlusion is the optional "Advanced OpenGL" `ARB_occlusion_query`, with a frame of lag (`WorldRenderer.checkOcclusionQueries`), which the port keeps as vanilla | GL: opt-in only (fewer `glCallLists`, same pixels, different trace) | yes | not yet (C1 culls entities only) | est. 30-80 % fewer sections underground / in mountains at view 16-32 | L | See SOD-6 |
| C3s | **Angle occlusion and the ray "portal" tree** (`getAngleVisibilityMask*`, `RayOcclusionSectionTree`: 12 sampled steps) | no (heuristics; false negatives possible) | - | GL-no | no | - | - | - | **Not ported.** Use the provable parts only (C2s); hidden geometry the graph misses goes to M2 Hi-Z |
| C4s | **Fog occlusion**: skip sections beyond the opaque fog distance (`getEffectiveRenderDistance`), plus the sky skip under water (MC-152504 fix) | **exact form** | 1.6.4: terrain beyond the fog end is fog-coloured, but the sky behind it is not; culling would show sky | GL-no | yes | not yet | small (fragment cost) | S | **Exact form (SOD-11):** never cull. Sections wholly beyond the fog end draw with a cheap pipeline: depth plus the fog colour; texture fetch only for alpha-tested quads. Only for fog modes where the fog factor saturates exactly (linear at or past end). No sky skip |
| C5s | **Async graph culling + frame-independent task scheduling** (PR #2887, 0.9.0/0.9.1: "avoids frame drops when the camera moves") | **exact form** | - | GL-no | yes | partly: VK11 moved per-section tests to the GPU | CPU off the frame | M | A stale result is exact only if it is conservative for the current eye. Sodium's own "wide" variant (visible from anywhere in the neighbouring sections) is the model: compute the BFS for the eye box (camera section +-1) on a worker; reuse it while the eye stays inside. Part of SOD-6 |
| C6s | **GPU occlusion** (Nvidium: mesh / task shaders rasterise region and section boxes against depth, a temporal pass for the newly visible; LGPL-3.0, NVIDIA Turing+) | **exact form** | - | GL-no | modern tier | planned **M2** (two-phase Hi-Z) / **M4** (mesh shaders) | large hidden sets | M / L | Two-phase is exact only if the opaque draw order does not matter: coplanar ties across sections (VK11 saw 1-pixel 3/255 differences in `water`). M2 must order the phase-2 commands like phase 1, or accept only provably tie-free sections |

### 2.3 Meshing (chunk building)

| # | technique | lossless? | 1.6.4? | GL | VK | done here | gain | effort | parity risks and the exact form |
|---|---|---|---|---|---|---|---|---|---|
| M-a | **World snapshot for workers** (`world/cloned/ClonedChunkSection`, `ClonedChunkSectionCache`, an LRU shared by neighbouring builds) | yes | yes | yes (same mesh) | yes | partly: `mesh_ahead.rs` copies a `MeshInput` (3 x 3 columns x 3 sections), proves it equals the world, then uses the worker's mesh. No clone cache | copy cost (est. 10-20 % of a worker mesh) | S | none: the equality proof stays |
| M-b | **Flat level slice**: a 3 x 3 x 3 section array with direct indexing instead of map lookups (`world/LevelSlice`) | yes | yes | yes (same mesh, trace identical) | yes | not yet: `ChunkMapView` goes window -> chunk -> section -> nibble with a bound check on every read (`block_renderer.rs` 69-250) | the "ChunkMapView lookups" hot spot (PERF 8.4) | M | Reads beyond +-1 section: some 1.6.4 renderers read further (doors y +-1 across a section edge, beds, pistons, tall plants). The slice keeps the escape flag (`ViewBound`) and falls back to the map. Proof: byte-identical `CompiledChunk` over the scene worlds + gltrace |
| M-c | **Light-data cache** (`model/light/data/ArrayLightDataCache`: packed light / AO / flags per block of the section + 2, flat array) | yes | yes | yes | yes | not yet: `light_color`, `ao_light`, `raw_brightness` are recomputed per corner sample | AO tesselation is the top meshing cost (PERF 8.4) | S-M | Cache the **inputs** only, never Sodium's pipeline: 1.6.4's `getMixedBrightnessForBlock` with its neighbour rule for slabs, farmland and stairs; `getAmbientOcclusionLightValue` (0.2 / 1.0); the `canBlockGrass` flags that pick the corner samples. Keyed by the VK-S `slab_shading_fix` and VK-L `client_relight` overlay states. Proof: identical meshes |
| M-d | **Smooth-light pipeline rewrite** (`SmoothLightPipeline`: fixes MC-148689, MC-12558, MC-138211, MC-11783, MC-108621, MC-260989; caches per-face results; fast path for aligned full faces) | **exact form** | - | yes (caches only) | yes | not yet | part of M-c | S | Take the **per-face reuse** (a block's quads on the same face share the 4 corner results: grass side + overlay, double plants) and the aligned-face fast path *only where 1.6.4's maths gives the same floats*. Every bug fix stays out of core (VK-S is already the explicit option for one of them) |
| M-e | **Biome colour cache** (`world/biome/LevelColorCache`, a box blur over the slice) | yes | yes: 1.6.4 grass / leaves / water average 3 x 3 biomes per block (`color_tint`, `block_renderer.rs` 718), 9 biome lookups per tinted block | yes | yes | not yet | est. 5-10 % of meshing in grass / forest | S | No blend radius: keep 1.6.4's 3 x 3 integer average (`r/9`), the spruce / birch constants, the swamp water `0xE0FFAE`; cache per (x, z) and colour kind |
| M-f | **Fluid renderer** (`DefaultFluidRenderer`: smooth-lit fluids, cached heights) | **exact form** | yes (`renderBlockFluids`) | yes | yes | not yet | est. 5-15 % of meshing in ocean / river sections | S | Keep 1.6.4's flat fluid light (`LiquidBlock.getLightColor`: max of the cell and the one above), its flow angle and its corner heights. Cache only `getFluidHeight` per corner column: each value is read by 4 blocks |
| M-g | **Builder buffers reused per thread** (`ChunkBuildBuffers`, `ChunkBuildContext`; 0.5.0: "allocation rate -80 %") | yes | yes | yes | yes | partly: `Tesselator::end` keeps its allocation (PERF 8.4), VK-A audit | allocation | S | none |
| M-h | **Worker pool + job queue, cost and upload estimators, defer modes** (`compile/executor/*`, `compile/estimation/*`, `DeferMode`, `ChunkUpdateTypes`) | **exact form** | 1.6.4 decides **which sections compile in which frame** (`MeshQueue::take_next` = `compileChunks` with `DirtyChunkSorter`); that is visible during loading and after block changes | yes | yes | partly: `mesh_ahead.rs` makes vanilla's next picks ahead on workers, uploads stay in pick order; C2 fill gate is a perf-layer option | smoother frames | M | Sodium's scheduler changes when geometry appears. **Exact form (SOD-12):** keep vanilla's picks. Use the estimators only to choose *which guesses* to mesh ahead and how many workers to wake; add Sodium's clone cache and per-thread scratch |
| M-i | **Shape-comparison cache** for face culling (`ShapeComparisonCache`, voxel shapes) | n/a | 1.6.4 `shouldSideBeRendered` is a table / override per block id | - | - | already a table (`block_render_table.rs`) | - | - | - |
| M-j | **Section visibility data** made while meshing (`VisGraph`-style 6 x 6 face connectivity) | yes | input for C2s | - | yes | partly: C1 `FaceMasks::scan` already extracts the whole-cell opaque, eye-independent quads of layer 0 (`occlusion.rs` 141-235) | - | S (inside SOD-6) | see SOD-6 |

### 2.4 Textures, lightmap, sky, clouds, weather

| # | technique | lossless? | 1.6.4? | GL | VK | done here | gain | effort | parity risks and the exact form |
|---|---|---|---|---|---|---|---|---|---|
| X1 | **Animated sprites uploaded only when visible** (`mixin/features/textures/animations/tracking/*`: sprites marked active by the chunk mesh, particles, GUI, fluids) | **exact form** | yes: `TextureMap.updateAnimations` ticks and uploads every animated sprite each tick | GL: opt-in (uploads are in the trace) | yes | **done** SOD-8 (`anim_lazy.rs`; VK-D's `animated_textures` is the freeze toggle) | vanilla 16x: no CPU change, bytes -50 % in view and -100 % out of view; HD 128: 0.63 -> 0.41 ms (section 5.2) | S-M | Every sprite's `frameCounter` still ticks, so the animation phase is vanilla's. A sprite becomes "used" when a drawn section's sprite set includes it (the mesher records the animated sprite ids per layer), or when a particle, item, entity or GUI draw uses it. Upload the current frame before the first draw that needs it. Clock / compass (`TextureClock`, `TextureCompass`) follow the same rule |
| X2 | **Lightmap upload only when dirty** | yes | 1.6.4 updates once a tick | yes | yes | **done** (PERF 16.2 fix 3) | 0.28 ms | - | - |
| X3 | **Clouds**: geometry cached, pointer writes (`CloudRendererMixin`, 0.4.7) | yes | 1.6.4 rebuilds fancy clouds every frame | GL-no | yes | **done** N5 (`l_clouds` 0.185 -> 0.075 ms; the shader scroll was not exact, so built once per frame for both passes) | - | - | - |
| X4 | **Sky / stars** static buffers | yes | yes | GL-no | yes | **done** N5 (sky lists 169 -> 1 draw) | - | - | the under-water sky skip is not exact (C4s) |
| X5 | **Mipmap improvements** | no (look) | 1.6.4 has none | - | option | F5 (off) | - | - | - |

### 2.5 Entities, block entities, particles, text, immediate mode

| # | technique | lossless? | 1.6.4? | GL | VK | done here | gain | effort | parity risks and the exact form |
|---|---|---|---|---|---|---|---|---|---|
| E1 | **Entity culling by the section graph** (`EntityRendererMixin.shouldRender` -> `isEntityVisible`) | **exact form** | - | GL: with C1 (perf layer) | yes | partly: C1 dry-draw by proven occluders (`occlusion.rs`); no graph | dense mob farms behind walls | S (after SOD-6) | 1.6.4 renderers keep model poses in **shared structs** (C1 found it: a roosting bat's pose feeds the next bat). So the exact form is **dry, not skipped**: run the renderer and drop only the part geometry. Shadows, name tags (drawn through walls), leads and held items stay drawn. A graph-unreached section set becomes one more proof source for `Query::is_hidden` |
| E2 | **Fast model-part transforms and cuboid writing** (`ModelPartMixin`, `render/immediate/model/EntityRenderer`) | yes | yes | GL-no (display lists) | yes | **done** N1 / N1b (instanced parts, native matrix stack) | 0.4.10: "mobs and block entities up to 20 %"; 0.8: "7-10 % in busy worlds" | - | - |
| E3 | **Glint / special effects batching** | yes | yes | GL-no | yes | **done** N3 (glint one call) | 0.4.10: "up to 300 %" | - | - |
| E4 | **Block-entity culling by the graph** | **exact form** | - | as E1 | yes | partly C1 (chests, ender chests, signs, skulls dried) | - | S | same dry rule; vanilla's 64-block limit stays |
| P1 | **Particle vertex build without quaternions** (`QuadParticleRenderStateMixin`) | yes | 1.6.4 uses `rotX`, `rotZ`, ... (no quaternion) | - | yes | **done better**: VK12 GPU billboards | - | - | - |
| P2 | **Particle frustum culling** (older Sodium option) | yes | 1.6.4 draws every particle | yes | yes | **done** VK1 (exact, on by default) | part_storm 0.53 -> 0.50 ms | - | layer 3 excluded (own GL state); kept |
| F1x | **Text glyph intrinsics** (`BakedGlyphMixin`) | yes | yes | GL-no | yes | **done** N2 (one batch per layer; F3 937 -> 33 draws) | - | - | - |
| I1 | **Vertex writer intrinsics / no per-frame garbage** (`BufferBuilderMixin`, off-heap `MemoryIntrinsics`) | yes | - | - | - | n/a in Rust; VK-A audit done | - | - | - |

### 2.6 Platform and driver

| # | technique | lossless? | GL | VK | done here | notes |
|---|---|---|---|---|---|---|
| D1 | **"No error" GL context** (`KHR_no_error`, 0.5.0: "skips CPU overhead in the driver") | yes (by spec) | opt-in for player builds, measured first; parity runs keep the default context | n/a (validation off in release) | not yet | small, driver-dependent; GL-side only (SOD-14) |
| D2 | Driver workaround / probe system | - | - | - | n/a | - |
| D3 | Frames in flight / render-ahead limit, persistent mapping | yes | - | yes | **done** (VK5 frame loop, F frames, mapped rings) | - |
| D4 | Sodium Extra toggles (fog, sky, stars, sun / moon, clouds, animations, particles, details, FPS overlay, "steady debug HUD") | toggles change the look on purpose | both | both | **done** VK-D / VK-P / VK-FOG / VK-F (defaults vanilla) | a "steady F3" refresh interval would be one more VK-D key, default off |
| D5 | LOD beyond the view (Voxy / Distant Horizons; not Sodium) | look feature | - | yes | planned (D4 `lod` field, VK11 table) | outside this plan |

---

## 3. What we already have compared with Sodium

| area | Sodium (26.x, 0.9) | our Vulkan path (main + VKDIFF) | verdict |
|---|---|---|---|
| buffers | regions 8 x 4 x 8, arenas, staging | regions 8 x 8 x 16, arenas per layer, staging ring, deferred frees | equal |
| vertex | 20 B quantised (not exact) | 28 B exact `f32` | Sodium smaller; SOD-5 closes it exactly |
| index | shared quad IB | shared quad IB | equal |
| face culling | per-section facing masks on the CPU | facing buckets, then on the GPU in VK11 | ours further |
| draw | multidraw / indirect from the CPU, cached per region | GPU-built commands + `DrawIndirectCount`, CPU list only for translucent | ours further (translucent: SOD-7) |
| frustum | CPU per section in the BFS | octree + compute | ours further |
| occlusion | graph BFS (async since 0.9) + angle / ray heuristics | **none for terrain**; C1 for entities | **gap**: SOD-6, then M2 |
| translucency | per-section quad sort (BSP / topo / distance) | vanilla order (no sort), by design | correct for 1.6.4 |
| meshing | flat slices, light / colour caches, worker pool with estimators | vanilla's renderer, `ChunkMapView` lookups, exact mesh-ahead on workers | **gap**: SOD-1..4, SOD-12 |
| entities / GUI / particles | CPU intrinsics | instanced / batched GPU paths (N1-N3, N5, VK12) | ours further |
| textures | visible-only animation uploads | all uploads (vanilla); lazy uploads with `MC_LAZY_ANIMATION` | **done** (SOD-8) |

### 3.1 The 1.6.4 differences that shape every port

- **No block states and no JSON models.** A block is an id plus 4 bits of metadata. `RenderBlocks` (our `block_renderer.rs`
  plus the generated table) computes geometry procedurally, per render type. Sodium's quad / model abstractions
  (`ModelQuadView`, `BakedQuad` caches) have no counterpart. What carries over is the *data access* (slices, caches).
- **Sections and passes.**
  - Each 16^3 `RenderChunk` holds two layers. The opaque layer 0 has alpha test always on; the translucent layer 1 holds
    water, ice and portals.
  - Display lists are drawn by `glCallLists`, grouped per 1024-block render origin.
  - With fancy graphics, layer 1 is drawn twice: a depth-only pass, then the blended pass.
  - Modern MC has 4-5 render types and per-section quad sorting.
- **Order is part of the picture.**
  - Opaque: equal-depth ties under `LEQUAL` (grass overlays, coplanar block faces).
  - Translucent: the near-to-far section order with vanilla's re-sort threshold and int-cast quirk, and the mesher's quad
    order inside a section.
- **Culling quirks to keep.**
  - The `visible` flag is re-tested 1/16 per frame and stays up to 16 frames after a section leaves the view.
  - "Advanced OpenGL" occlusion queries lag a frame.
  - The F3 "C: / F: / O: / E:" counters come from vanilla's flags, so any new culling must not change those counts.
  - Compile scheduling reads the `visible` flag, so the graph must not feed the compile order.
- **The light model.**
  - Vanilla smooth light and AO: `getMixedBrightnessForBlock` with its slab / farmland / stairs neighbour rule, the
    0.2 / 1.0 AO values, `canBlockGrass` corner selection, and partial-block sampling offsets.
  - Flat fluid light.
  - The 16 x 16 lightmap, updated once a tick.
  - Sodium's fixes to these are exactly what core must *not* take.
- **Fixed function.** Fog is linear / exp / exp2, planar or radial (`GL_NV_fog_distance` on NVIDIA, the goldens' GPU). Colour
  is per vertex with no normals. Our Vulkan shaders replay this (VKDIFF: per-vertex fog distance, multiplied linear scale,
  `NoContraction`).
- **Tessellator.** `GL_QUADS` only for terrain, split (0 1 2)(0 2 3). Vertex positions are `f32` relative to the section after
  `setTranslation`.

---

## 4. Phased plan (after "Vulkan fully native")

Order by gain / effort. "Both" = the GL renderer takes it too, because the mesh bytes (and so the GL trace) are identical.
Each slice keeps the GL scenes at 0.000 % and `gltrace.py` at `GLTRACE OK`. Vulkan slices also pass the look gate
(`screens.py --renderer vulkan`) with no scene worse than before, plus `MC_GFX_DIFF` byte-identity of the option on vs off.

| id | size | slice | renderers | needs | proof of identity |
|---|---|---|---|---|---|
| **SOD-0** | S | **Measurement first.** A `mesh_bench` example: `compile_all` and per-section ns over fixed worlds (explore, forest, jungle, ocean, cave, superflat), median of 7. The cave / mountain occlusion scenes and view 16 / 24 / 32 fly paths of section 5. F3 / stats: sections listed vs drawn, vertex bytes, arena slack | - | - | numbers only. **Done 2026-10-23: the mesher part** (`mesh_bench.rs`, section 5.1); the fly paths and F3 counters are left |
| **SOD-1** | M | **Level slice for the mesher.** Flat arrays for the 3 x 3 x 3 sections around the built one (ids, metadata, block and sky light, biome ids). Built once per compile, from the world or from `MeshInput`; `ChunkMapView` reads go through it, with the out-of-slice escape fallback. Also a **clone cache** shared by neighbouring `MeshInput`s (Sodium's LRU idea) | both | SOD-0 | `CompiledChunk` byte-identical old vs new over every scene world and 10 k random sections; `gltrace` 40/40; screens 0.000 % **Done 2026-10-23** (`level_slice.rs`: ids, metadata, the light values the mesher asks for and biome ids of the section plus 1 cell; -15 % per section on terrain, -6 % superflat; byte-identical over 15 055 sections in 5 modes; section 5.1). The clone cache is left for SOD-12 |
| **SOD-2** | S-M | **Light / AO input cache** (20^3 lazily filled `i32`s: `light_color` with the neighbour rule, `ao_light`, flags) **+ per-face corner reuse**. 1.6.4 maths unchanged | both | SOD-1 | as SOD-1, plus a unit test: cache vs direct over random worlds with slabs, stairs, farmland, `slab_shading_fix` on / off, relight overlay on / off **Done 2026-10-23** (`LightCache` in `block_renderer.rs`: 20^3 lazily filled entries of `light_color` and `ao_light`, one lookup per `sample`; -16.6 to -21.2 % `compile_all` on top of SOD-1, byte-identical over the bench worlds with every AO / fast-fancy / `slab_shading_fix` / relight-overlay combination; section 5.1). A separate per-face corner reuse was not needed: vanilla's corner rules reuse already, and the cache serves every other repeat |
| **SOD-3** | S | **Biome tint cache** (grass, foliage, water; 18 x 18 per compile; 1.6.4's 3 x 3 integer average) | both | SOD-1 | as SOD-1 (biome-border worlds) **Done 2026-10-23** (`TintCache` in `block_renderer.rs`: per kind the colour of each biome column of the 18 x 18 window and the average of each of the 16 x 16 columns, filled on first read; -0.4 to -1.7 % `compile_all` on top of SOD-2, small: the 3 x 3 average was a minor cost; byte-identical over 20 k+ sections incl. swamp, river and a synthetic world with a new biome every 3 blocks; section 5.1) |
| **SOD-4** | S | **Fluid corner-height cache** | both | SOD-1 | as SOD-1 (oceans, rivers, lava falls) **Done 2026-10-23** (`FluidCache`: corner heights per (corner, water / lava) and the raw light of the fluid face per cell, lazily; -0.3 to -0.7 % in real worlds, -8 % per section in the synthetic fluid world; `liquid_light_color` moved onto the cache; byte-identical over 23 k sections; section 5.1) |
| **SOD-5** | M | **Exact palette vertex** (16-20 B): per-section `f32` palettes in a storage buffer; the vertex holds u16 indices + colour + light. The encoder self-checks and falls back to 28 B per section. M1's buffer device address / vertex pulling reads it; the VK11 cull table is unchanged | Vulkan | VKDIFF landed | Vulkan frames byte-identical to the 28 B path (`MC_GFX_DIFF=vertex_palette`, look gate unchanged per scene); vertex bytes / section in stats | **Done 2026-10-23** (`vk_vertex_palette`, default on: 16 B vertex, per-layer palette buffer, raw fallback above 65536 values; `palette_diff.py` = `MC_GFX_DIFF=vertex_palette` byte-identical over 5 500 cameras (watertight on) and 2 500 (off) in 5 scenes and 100 each in 13 more; explore 68 342 -> 39 350 B a section; `terrain_bench` dense GPU ms -3 to -14 %, encoder +19 us a section; `docs/decisions/pending/sod5-palette-vertex.md`)
| **SOD-6** | L | **Exact visibility-graph culling** (details below) | Vulkan; GL opt-in perf-layer key, default off | SOD-0; C1 `FaceMasks` | `MC_GFX_DIFF=section_graph:2000:seed` on cave / mountain / village worlds; a brute-force ray test; F3 counters unchanged; compile order unchanged (`mesh_order_log`); **DONE 2026-10-23 (SOD-6 + SOD-6b, `sod6-section-graph.md`)**: exact graph on a worker; the original's per-section matrices crack the seams, so the exact rule culls 0-3 %. Vulkan option `vk_watertight_seams` (default on, not vanilla: seam-exact vertices) lets seam faces block: 95 % of sections left out in caves, 20-45 % on the surface, graph on = off byte-identical (10 000 cameras x 2 seeds), GPU -10..-80 %, frame time unchanged (CPU-bound). `section_graph` default on for Vulkan, `section_graph_gl` off |
| **SOD-7** | M | **Translucent pass on the GPU in vanilla order**: a prefix-sum compaction over the game's list (3 small dispatches), command order = list order across region arenas | Vulkan | VK11 | translucent scenes (`water`, `view_water`, ice) byte-identical to VK11's CPU path; **DONE 2026-10-23 (`sod7-gpu-translucent.md`)**: 3 dispatches (flag + group scan, scan of the totals, scatter), one `DrawIndexedIndirectCount` per run of one region (the per-region arenas force it), `MC_GFX_DIFF=vk_gpu_translucent` ~10 000 cameras identical, terrain passes' CPU -25..-33 % in an ocean (-13..-17 % in the bench world), GPU unchanged, draw calls up |
| **SOD-8** | S-M | **Animated sprites uploaded only when used**: per-layer animated-sprite sets from the mesher, use marks from particles / items / GUI / entities, a lazy upload before the first use, one batched copy per frame | Vulkan; GL opt-in | - | `part_*`, `view_water`, lava / fire / portal / clock / compass scenes byte-identical over 200 frames (animation phase); upload bytes per frame | **Done 2026-10-23** (`anim_lazy.rs`, `MC_LAZY_ANIMATION`, default on with Vulkan: the mesher's per-layer sprite sets come from a scan of the vertices' u / v (`CompiledChunk::anim`, +2.2 % of a compile, equal to a brute force over 5 299 sections); the frame's first terrain pass writes the sprites of the visible sections of both layers (the native terrain copies its atlas once per frame, before the first pass) and of the frame's block particles; the GL texture, the GUI / hand copies and the compass / clock are written when a draw asks for the sprite. Frame hashes identical over 200 frames in `anim_*`, `view_*`, `portal_*`, `part_*`, `hud_anim_a3`, `ents_items` and a 53-scene sweep, Vulkan and GL; section 5.2)
| **SOD-9** | S | **Graph -> entity / block-entity dry-draw**: C1's `Query::is_hidden` also accepts "every section the bounds touch is unreached by SOD-6" | both with C1 | SOD-6 | C1's random-camera differential (`MC_OCC_DIFF`) |
| **SOD-10** | S-M | **Early-Z split of layer 0** (solid without `discard` + cutout), with the coplanar-order guard | Vulkan | measure first (only when GPU-bound) | `MC_GFX_DIFF` + look gate; a mesh-level unit test for the guard. **Done as an option, default off** (`vk_solid_split`): no gain on an RTX 4060 Ti (explore 4K +17 %, forest 1080p +10 %); iGPU measurement pending. See docs/decisions/pending/sod10-solid-split.md |
| **SOD-11** | S | **Fully-fogged sections pipeline** (depth + fog colour) | Vulkan | SOD-0 shows GPU time beyond the fog | `MC_GFX_DIFF` at Far / view 32 with each fog mode |
| **SOD-12** | M | **Mesh-ahead scheduling**: a cost estimator per section kind (empty, solid, fluid, foliage) for the guesses, worker wake-up by budget, per-thread scratch, clone-cache reuse. Vanilla's picks and upload order untouched | both (perf layer) | SOD-1 | `mesh_order_log` identical; screens 0.000 %; 1 % lows in `fly` / chunk-load storm **Done 2026-10-23** (`mesh_ahead.rs`, `block_renderer::scratch`: the clone cache (column snapshots shared by the copies, LRU 256, dropped by the dirty marks, still compared with the world at `take`), a guess depth that follows the picks, per-thread storage for the mesher's caches; all default on. Main thread per picked section in the mesh-ahead sim -41 % (6 picks a frame) to -81 % (40 picks a frame on 8 workers); the real client at a 120 fps cap spends 10 % (load) to 14 % (flight) less main-thread time per compiled section, 1 % low 64 -> 66 fps and p99 9.96 -> 9.66 ms (small, near the noise). **The cost estimator did not pay and is not in the game** (`mesh_cost.rs`, test only: fitted R2 0.95, but the pass over the ids costs the main thread more than the choices save). Picks with and without workers identical over 260 frames, `CompiledChunk` identical over 45 000 sections (scratch) and 167 pipeline sections with edits; screens 42/42 at 0.000 %; section 5.3) |
| **SOD-13** | M / L | **M2 two-phase Hi-Z** (already planned), now behind the graph, with the tie-order rule of C6s | Vulkan modern | SOD-6, VK11 | as M2 |
| **SOD-14** | S | GL `KHR_no_error` context as a player-build option | GL opt-in | - | screens 0.000 % with it on; FPS A/B |
| **SOD-15** | S | **Opaque regions drawn nearest first** (GPU plan and CPU groups sorted by the distance to the region box; early-Z) | Vulkan | VK11 | `MC_GFX_DIFF=vk_opaque_front_to_back` (CPU lists 39 999 / 40 000 identical, GPU path = its own noise + a few tie pixels), look gate unchanged; **DONE 2026-10-23 (`sod15-opaque-front-to-back.md`)**: GPU ms of the opaque pass -34 % (sg_mountain 720p) .. -13 % (occl_caves), 0 in cave / flat scenes |
| **SOD-E** | S to measure, M to build | **CPU back-face culling of entity cuboids and item quads** (Flerovium-style: a cuboid's faces that show their back to the eye are not submitted). Exact form and hooks in 4.3 | Vulkan (N1 / N3 sinks); GL opt-in only, default off | SOD-1..4 landed; an entity vertex bench (SOD-0 style: `n1_mobs`, `occl_open`, `ep_shadows`, 130 dropped items) shows vertex work as the limit | `MC_GFX_DIFF=entity_backface` byte-identical on the entity and item scenes with random cameras; a unit test of the face test against a software rasteriser's window-space area (rotated, mirrored, near-plane cases) |

**Order.** SOD-0 -> SOD-1 -> (SOD-2, SOD-3, SOD-4 in parallel: separate functions, then one merge) -> SOD-6 -> SOD-5 ->
SOD-8 -> SOD-9 -> SOD-12 -> SOD-7. SOD-E comes after SOD-1..4 (user, 2026-10-22), and only if its entity vertex bench shows a gain. Then SOD-10 / SOD-11 / SOD-13 only
if SOD-0 shows the GPU as the limit.

**Order from 2026-10-23 on (profiling pass, `docs/research/SODIUM_GAPS.md`).** The remaining work is ranked by measurement for weak
integrated GPUs. Next: SOD-15 (opaque regions near to far), SOD-10 (solid / cutout split; the terrain fragment pass is 63-87 % of the GPU
frame at 4K), SOD-16 (entity batches as one indirect draw), SOD-17 (hidden entities bypass the emulator), SOD-18 (native model walk). Then
SOD-19..22 and SOD-7 / SOD-9. SOD-11 and SOD-13 wait for a re-measure after SOD-15. The briefs are in SODIUM_GAPS section 6.

### 4.1 Which slices may speed up the OpenGL renderer, and where GL stays vanilla

- **May take by default:** SOD-1..4 and SOD-12. They change how the mesher *reads* the world, not what it emits. The
  `TessBuffer` bytes, the display lists and the GL trace are identical, and `gltrace.py` proves it per slice.
- **Opt-in, default off in GL:**
  - SOD-6 graph culling, SOD-8 lazy uploads, SOD-9 and SOD-14.
  - They are pixel-identical but change the GL call sequence (fewer `glCallLists` / `glTexSubImage2D`, another context).
  - GL's job is to *execute vanilla's call sequence* as the parity reference. These are perf-layer keys, shown in the
    launcher with "same picture, not the reference path".
- **Never in GL:** display lists replaced by VBOs / multidraw, compact or palette vertices, facing buckets, GPU culling,
  sorting, early-Z split. That is the Vulkan path's territory.

### 4.2 SOD-6 in detail (the exact visibility graph)

1. **Wall cells are checked against the mesh, not taken from a block table alone.** A cell is a **wall** when all three
   hold:
   - It is a 1.6.4 opaque cube drawn by the standard cube path, so its sides are culled against opaque-cube neighbours by
     `shouldSideBeRendered`.
   - All six face sprites are opaque in every animation frame (C1's `OpaqueMap`).
   - No neighbour is an opaque cube that is *not* a wall. No face is drawn between two opaque cubes, so a wall next to a
     see-through opaque cube would leak.

   Every boundary between a wall and a non-wall cell must then carry a drawn, opaque, whole-cell quad facing the
   non-wall cell. C1's `FaceMasks::scan` reads exactly those quads from the finished layer-0 buffer, and a debug assertion /
   unit test checks the rule against it. Anything translucent, cut out, partial, unmeshed or outside the window is open.
   The slice audits the block table for 1.6.4's `isOpaqueCube` exceptions (fast vs fancy leaves, glass, ice, pistons,
   special render types).
2. **Per section**, flood-fill the non-wall cells (6-connectivity). Record which pairs of the 6 section faces connect (15 bits;
   Sodium's 6 x 6 encoding is the reference shape). A section with no mesh yet is all-open.
3. **BFS from the eye.**
   - Start from every section the eye's **1-block box** touches. This covers the near plane (0.05) and the third-person
     camera clip: a face closer than the near plane is clipped by the GPU and does not occlude.
   - Traverse only directions that point away from the start in their axis. Straight rays are monotone per axis, so this
     loses nothing.
   - Cross a section only through face pairs that connect.
   - No angle masks, no ray tree.
4. **Use.**
   - The result only *removes sections from the draw list* given to VK11's cull pass.
   - The game's `visible` flags, the compile order (`MeshQueue`), the F3 counters and C1's other decisions are untouched.
   - A worker computes it for the eye box (current section +-1) and reuses it while the eye stays inside: Sodium's async
     "wide" idea, made conservative.
5. **Proof.**
   - Unit: the BFS result vs brute-force rays from random eyes in random worlds (no false negative allowed).
   - Picture: `MC_GFX_DIFF=section_graph` random cameras on cave, ravine, mountain and village worlds, all byte-identical.
   - Mutants for the direction mask, the eye box and the closed-face rule.

### 4.3 SOD-E in detail (CPU back-face culling of entity cuboids and item quads)

What Flerovium does: when it writes a model cuboid into the vertex buffer it skips the faces whose outward normal points away from the camera, so
fewer vertices are built and sent. Here the picture must stay byte-identical, so the rule below is the exact form.

1. **Which faces may be skipped.** A face is skipped only when all of these hold at the draw:
   - The cull state is on with `glCullFace(BACK)` and `glFrontFace(CCW)`. This is read from the emulator's tracked state at the draw, never from the
     renderer's code (renderers switch it around parts: the block entities, the vehicles and the mooshroom's mushrooms enable or disable it). Cull off means every face stays.
   - The eye is behind the face's plane by a margin. The test uses the face's first triangle after the instance transform, in eye space:
     `dot(cross(p1 - p0, p2 - p0), p0) > eps * |cross| * |p0|`, with `eps` larger than the float error of the matrix chain. It takes the transformed
     vertices, not the stored normal, so a mirrored transform (negative determinant) flips the result exactly as the GPU's window-space area does.
   - Faces within the margin of edge-on stay drawn: the GPU decides them as before. A face that crosses the near plane is back-facing everywhere if the eye
     is behind its plane, so clipping does not change the answer.
   - Nothing reads the skipped face: no depth, no blending (a back face of a blended part is culled by the GPU too, so it is not in the picture), no stencil.
     Lighting uses the vertex normal of the face itself.
2. **Where it hooks.**
   - N1 instanced parts (`vk_entity_sink.rs`, `entity_model.rs` `Part::call_list`): a part mesh is static in a device buffer and an instance carries only a
     transform. A per-face skip needs a mask per instance: six facing buckets per mesh, like VK10's terrain buckets (an instance joins the draw list of
     each face it shows), or, better, the face test inside the instance culling compute pass of M2 / VK11, so no CPU work.
   - N3 items (`item_sink.rs`): the extruded slab of a sprite is two big faces (front, back) and the edge strips. One big face is always a back face from
     any eye, so a slab is halved by one comparison; the strips are tested one by one. The block-item faces collected between state changes are tested per face.
   - GL path: **not by default.** The parts are display lists (compiled once, replayed by `glCallList`), and GL's call sequence is the parity reference. The
     hardware already discards the back faces before rasterisation. A CPU test would need six sub-lists per part and changes the trace. An opt-in perf-layer
     key at most, and only if a measurement shows it pays.
3. **Expected gain: small, and it may end at no gain.** The GPU already culls back faces for free; what a CPU test saves is vertex-shader work (half of a
   cuboid's 24 vertices) and, for Flerovium, the CPU cost of writing them. Our parts are static GPU meshes: 462 mobs are about 66 k vertices, which a GPU
   shades in well under a millisecond; the VK profile says the entity cost is state switches and per-draw work, not vertex count. A CPU mask per instance costs
   more than it saves. So the plan is measure first: an entity vertex bench (the scenes above with vertex-shader time from `MC_GPU_TIMER`, and the instance
   count). Build the compute-pass form (no CPU cost) only if vertex work is a measured share of the entity GPU time; otherwise record "no gain" and close it.
4. **Proof.** `MC_GFX_DIFF=entity_backface` (option on vs off, byte-identical frames) on `n1_mobs`, `occl_open`, `ep_shadows`, the dropped-item and item-frame
   scenes with random cameras (close to a part, inside a large part, behind a mirrored model); the look gate unchanged; and a unit test of the face test against a
   software rasteriser (window-space signed area in `f64`) over random cuboids, rotations, mirrored transforms and near-plane crossings: no skipped face may be
   front-facing in the reference, and every face the reference culls and is outside the margin must be skipped.

---

## 5. Measurement plan

- **Scenes / paths** (existing tools: `perf_bench.py`, `perf_ab.py`, `MC_GFX_BENCH`, `examples/terrain_bench`, `frame_log.rs`,
  `MC_GPU_TIMER`, `MC_EMU_PROFILE`, the VK10 `DrawStats` F3 lines):
  - `spin` / `fly` at view 10 / 16 / 24 / 32, GL vs Vulkan.
  - **cave** (underground, view 16 and 32) and **mountain / ravine** for SOD-6.
  - **ocean / river** and **forest / jungle** (fluids, tint, foliage) for SOD-1..4.
  - A **chunk-load storm**: fly at sprint speed into new terrain, 60 s.
  - `part_storm`, lava / fire / portal rooms for SOD-8.
  - `terrain_bench` dense (8405 sections) for SOD-5 / SOD-7.
- **Metrics:**
  - Mesher: ns per section by kind; `compile_all` wall; main-thread meshing ms per frame.
  - Frames: average FPS, 1 % low, p99 frame time, main-thread CPU ms per frame.
  - Terrain: `record_us`, GPU ms; sections listed / drawn / graph-culled; vertex bytes and arena bytes per section.
  - Uploads: bytes and copies per frame.
  - Memory: RSS and device memory at view 32.
- **Method.**
  - Interleaved A/B rounds (>= 3, medians), PC idle; concurrent GPU load is noted, as the memory `gpu-shared-by-agents`
    asks.
  - Each slice reports before / after in a new PERF.md section.
  - Exactness gates come before any number counts: screens 0.000 % (GL), `GLTRACE OK` where the trace must hold,
    `MC_GFX_DIFF` byte-identical, and the look gate no worse per scene.

### 5.1 Measured (aws VM, release, `mesh_bench`)

How: `python -I tools/scripts/remote.py test --vm aws -- --profile release -p client --env MC_MESH_BENCH=1 -k mesh_bench` (add
`--env MC_MESH_BENCH_MODES=0,2:1,2:2` to compare reading modes and margins, `--test-timeout 3000`). The bench is a test in `crates/client/src/mesh_bench.rs`
(the client is a binary crate, so an `examples/` file cannot reach `render_world`). Worlds: `explore` (seed 3 spawn area, 625 columns, 4624 timed sections),
`forest` / `jungle` / `ocean` (the first seed whose `findBiome` finds the biome near the origin: seeds 1, 2, 2; 289 columns, 3600 timed sections),
`cave` (sections 0..4 of `explore`), `superflat` (1320 columns). Fancy graphics, AO 2. Each number is a median of 7 rounds after one warm-up round; with two
modes the rounds are interleaved and the order alternates. The VM was shared (load 14-70 from other agents' jobs), so only the interleaved ratios count.

Baseline, direct reads through the chunk map (µs for `compile_all`, ns per section):

| world | `compile_all` | timed sections | per-section mean | solid-section p50 | fluid-section p50 | vertex bytes |
|---|---|---|---|---|---|---|
| explore | 2 484 290 µs (2869 drawn) | 4624 timed | 254 418 | 666 405 | ~800 000 | 151 MB |
| forest | 1 030 437 µs (1380) | 3600 | 221 721 | 657 234 | ~780 000 | 88.6 MB |
| jungle | 1 146 138 µs (1337) | 3600 | 249 981 | 656 964 | ~830 000 | 108 MB |
| ocean | 1 063 180 µs (1328) | 3600 | 226 528 | 666 574 | ~810 000 | 89.3 MB |
| cave | 2 497 128 µs (2869) | 1445 | 773 314 | 677 815 | ~800 000 | 133 MB |
| superflat | 860 370 µs (1320) | 4624 | 39 360 | 368 673 | ~670 000 | 21 MB |

A section that draws something costs 0.35-0.85 ms (a surface section about 0.66 ms); a present section that draws nothing costs 15-30 µs (the 4096-cell
scan), an absent one 30 ns. The superflat's all-air sections cost 15 µs each.

SOD-1 (level slice, margin 1, full light) against direct reads, interleaved, same run:

| world | `compile_all` | per-section sum |
|---|---|---|
| explore | -15.0 % | -15.6 % |
| forest | -14.3 % | -14.9 % |
| jungle | -14.4 % | -15.4 % |
| ocean | -14.7 % | -15.1 % |
| cave | -15.3 % | -15.2 % |
| superflat | -5.9 % | -6.3 % |

Other modes in the first run (before the empty-section shortcut): margin 2 -14.6 %, margin 3 -14.0 %, ids and metadata only (no light) -11.5 % (explore,
`compile_all`); margin 1 was the cheapest in every world. A slice built for a section with no block cost more than the scan it saved (superflat +17 % at margin 2),
so such a section gets none. Where the rest of the time goes (tesselating, AO, the sprite lookup by name) is the work of SOD-2..4. The identity test
`level_slice_meshes_are_identical` compared 15 055 sections (plain and after random edits: blocks incl. ids above 255 and unregistered, metadata, block and sky light,
removed sections, height map entries, biomes; fancy and fast graphics, AO 0/1/2, with and without sky) between direct reads and five slice modes (full and ids-only,
margins 0, 1, 2, 16), from the chunk map and from a `MeshInput`-style copy (the escaped-read flag equal too): byte-identical.

SOD-2 (light / AO input cache over the SOD-1 level slice), VM idle, two runs 7 rounds each (second within 0.1 point), the slice without the cache against with it:

| world | `compile_all` | per-section sum | `compile_all` us before -> after |
|---|---|---|---|
| explore | -19.7 % | -21.0 % | 2 148 885 -> 1 723 523 |
| forest | -17.3 % | -17.4 % | 892 933 -> 737 726 |
| jungle | -21.2 % | -21.5 % | 991 972 -> 782 037 |
| ocean | -16.6 % | -16.4 % | 910 265 -> 759 212 |
| cave | -20.0 % | -19.3 % | 2 122 470 -> 1 698 630 |
| superflat | -17.9 % | -17.3 % | 839 029 -> 688 726 |

Solid-only sections (explore p50) 579 -> 529 us; sections that draw nothing 22.3 -> 22.8 us (noise). The identity test is `light_cache_meshes_are_identical`;
the bench modes are now `mode:margin:cache` (`MC_MESH_BENCH_MODES`, default `2:1:0,2:1:1`).

SOD-3 (biome tint cache) and SOD-4 (fluid cache), each against the state before it, interleaved, 7 rounds, aws (shared, load 15-55), two runs each (within 0.5 point; the signs
identical). The bench now has the worlds `swamp`, `river`, `tint_soup` and `fluid_soup` (synthetic: biome change every 3 blocks with grass / leaves / vines / water;
sources, flowing and falling water and lava) and the modes are `mode:margin:light:tint:fluid` (default `2:1:1:1:0,2:1:1:1:1`).

| world | SOD-3 `compile_all` | SOD-4 per-section sum |
|---|---|---|
| explore | -1.1 / -1.0 % | -0.0 / -0.4 % |
| forest | -0.5 / -0.6 % | +0.1 / +0.0 % |
| jungle | -0.8 / -0.8 % | -0.3 / -0.4 % |
| ocean | -0.8 / -0.9 % | -0.6 / -0.5 % |
| swamp | -0.4 / -0.8 % | -0.7 / -0.5 % |
| river | -0.6 / -0.7 % | -0.6 / -0.6 % |
| tint_soup | -1.5 / -1.5 % | -1.4 / -1.8 % |
| fluid_soup | -1.2 / -1.1 % | -8.2 / -8.1 % |
| cave | -1.0 / -1.1 % | -0.3 / -0.3 % |
| superflat | -1.7 / -1.7 % | +0.3 / +0.2 % |

Both are small: the plan's 5-10 % / 5-15 % estimates did not hold (the tint average and the corner heights are a small part of a section's cost; the SOD-1/2 reads
and the tesselation are the rest). Identity tests: `tint_cache_meshes_are_identical`, `fluid_cache_meshes_are_identical`.

### 5.2 Measured: lazy animated-sprite uploads (SOD-8, PC, RTX 4060 Ti, Vulkan, release)

How: `python -I tools/scripts/anim_check.py --renderers vulkan --frames 300 --rounds 5 anim_blocks7 anim_away anim_hd64 anim_hd64_away anim_hd128 anim_hd128_away anim_hd256 anim_hd256_away`.
The client runs the scene with the animation live (`MC_ANIM_RUN=<frames>:<file>`: one tick of every sprite per frame, each finished frame hashed) once with
`MC_LAZY_ANIMATION=0` and once with `=1`; the hash lists are identical in every row. `anim_blocks7` has water, lava, fire and a portal in view, `anim_away` is the same
world seen from behind them (no section with an animated sprite in view); `anim_hd<N>` runs them with a fixture pack whose seven animated block sprites are N x N texels
(16 frames; `tools/screens/scene_packs.py`). Upload bytes per frame are the GL atlas texture, the native terrain's image and the GUI copies together; time is the main
thread per frame (tick and draw calls). Medians of 5 interleaved rounds:

| scene | bytes / frame eager | lazy | main thread ms eager | lazy |
|---|---|---|---|---|
| anim_blocks7 (vanilla 16 x 16, in view) | 19 115 | 9 557 | 0.341 | 0.332 |
| anim_away (vanilla, out of view) | 19 115 | 0 | 0.325 | 0.325 |
| anim_hd64 | 114 688 | 57 344 | 0.379 | 0.342 |
| anim_hd64_away | 114 688 | 0 | 0.366 | 0.324 |
| anim_hd128 | 458 752 | 229 376 | 0.626 | 0.405 |
| anim_hd128_away | 458 752 | 0 | 0.602 | 0.324 |
| anim_hd256 | 1 835 008 | 917 504 | 1.749 | 0.697 |
| anim_hd256_away | 1 835 008 | 0 | 1.727 | 0.324 |

In view, half the bytes go: the eager path also writes every frame into the GL atlas texture (entities, the hand and particles sample it), which the lazy path writes
only when a draw samples the sprite. With vanilla textures the main thread saves nothing measurable (a frame's uploads are 1 KB each); with an HD pack it saves up to
1.4 ms a frame (256 x 256) and out of view the frame costs what a frame without animation does. The vertex scan in the mesher is 2.2 % of a compile (9 146 ns of
410 794 ns per section, 5 299 sections of the bench worlds with water, lava, fire and portal blocks scattered in; `animated_sprite_sets_match_a_brute_force_scan`).

### 5.3 Measured: mesh-ahead scheduling (SOD-12, PC, release)

**What changed.** (1) The nine columns of a guess's `MeshInput` are `Arc` snapshots of the whole column shared by the copies of neighbouring sections (`ColumnCache`, LRU of 256 columns,
dropped when a section of the column is marked; `MeshInput::matches` still compares the copy with the world when the mesh is taken, so a stale snapshot costs a refused mesh, not a wrong
one). Before, each guess cloned 27 sections (380 KB, 135 allocations) on the main thread. (2) The number of guesses in flight follows the sections the last 8 frames picked (1.5 x the most,
four per worker at least, 16 at most; four per worker again when more than a fifth of the guesses taken were not done in time). With a fixed four per worker a frame that picks more
sections than that meshes the rest inline on the main thread while the workers idle. At the 120 fps cap the load picks 76 sections in the worst 1 % of frames (169 at most), at 800 fps 1 (5 at most).
(3) The light / tint / fluid caches of the mesher keep their arrays per thread (`block_renderer::scratch`). A section with no block is not copied.

**Sim** (`ahead_bench` in `mesh_ahead.rs`: all sections of a generated area dirty, each simulated frame takes N picks with the real `MeshQueue::take_next`, takes the meshes made ahead or compiles inline,
predicts the next picks, then sleeps 5 ms for the workers; the camera flies on; medians of 9 interleaved rounds, PC shared). Main thread milliseconds per picked section (compiling it inline: 0.21-0.35):

| world, workers, picks a frame | old (4 per worker, 27 sections cloned) | clone cache | depth | both |
|---|---|---|---|---|
| explore, 8, 6 | 0.0391 | 0.0230 | 0.0380 | **0.0232** (-41 %) |
| explore, 8, 40 | 0.0610 | 0.0552 | 0.0194 | **0.0116** (-81 %) |
| jungle, 3, 12 | 0.0487 | 0.0422 | 0.0249 | **0.0169** (-65 %) |
| ocean, 8, 12 | 0.0266 | 0.0149 | 0.0260 | **0.0152** (-43 %) |

The copy is the part that goes (0.0227 -> 0.0034 ms per section in the explore world, 175 columns copied for 538 guesses); what is left is `take`'s comparison with the world (27 sections, 0.009) and
`likely_next` (0.0065), both needed for the proof that the mesh equals the inline one. The depth matters when a frame picks more than 4 per worker (the "inline" part of the 40-pick row: 0.0476 -> 0.0027).
The per-thread storage: -0.5 to -1.4 % of a compile (explore -0.96, jungle -0.56, ocean -1.42, superflat -0.88, fluid_soup +0.15; `scratch_bench`).

**Real client** (perf_bench world, view 10, 120 fps cap, Vulkan, 63 s of load / 10 s spin / 20 s flight; `sumab` of three clean rounds, a round is clean when its terrain pass costs under 0.2 ms: another
agent's game drawing at the same time makes it 10 x slower). 

| | old build | same build, 3 switches off | new |
|---|---|---|---|
| load: `updatechunks` ms per compiled section (27 400 sections) | 0.265 (7 runs) | 0.257 (6) | **0.238** (5), -10 % |
| load: `ahead_predict` + `ahead_take` ms in the phase | - | 803 | **528**, -34 % |
| load: p99 frame ms, 1 % low fps | 9.96, 64 | 10.03, 63 | 9.66, 66 |
| flight: `updatechunks` ms per compiled section (34 000) | 0.1595 | 0.1591 | **0.1377**, -14 % |
| flight: `ahead_predict` + `ahead_take` ms in the phase | - | 438 | **310**, -29 % |
| flight: p99 frame ms, 1 % low fps | 11.32, 85 | 11.50, 83 | 11.07, 86 |

In every matched round the new build is below the old one (-7 to -14 % per section in the load). The meshes made ahead and used: 14 450 / 14 584 / 14 977 of 27 400 picks (the rest are
sections with nothing to draw), refused 96 / 99 / 183 (deeper guesses are overtaken by more changes), late 25 / 29 / 15. Uncapped runs (800 fps, one pick a frame, so the depth stays at four per worker) were too noisy to read: other
processes on the PC moved the same build by 30 % from one round to the next.

**The cost estimator** (`mesh_cost.rs`): one pass over a section's ids counts the cells of five classes (air, solid cube, fluid, foliage, other) and the cells beside air along x and y; a linear
model fitted to the compile times of 8 877 sections of the bench worlds gives R2 0.95 and a mean relative error of 12.5 % (the mean of each dominant class: R2 0.20, 58 %). As the scheduler (skip
empties, bound the compile work in flight to a budget of 3 ms per worker) it brought nothing: 94 % of the guesses were used already, the workers have idle time, the picks do not depend on it (the
queue is FIFO in pick order), and the pass costs 3-6 us a candidate, +7 % of the remaining mesh-ahead cost in the sim. Not in the game; `cost_model_fit` reproduces the fit.

**Proofs.** `mesh_ahead::tests::meshes_made_ahead_are_the_inline_meshes` (260 frames of predict / take with the cache and the adaptive depth on, three edits of the world announced and unannounced:
167 meshes equal the inline ones, 14 refused, and the sequence of picks equals that of a queue that never saw a worker), `a_copy_meshes_as_the_world_and_notices_changes` (1 744 sections through
the cache and without it, stale snapshots refused), `mesh_bench::scratch_meshes_are_identical` (45 000 compiles of every bench world, plain and edited), screens `all` over 42 terrain scenes with the
performance layer: 42/42 at 0.000 %. A real run's `MC_MESH_ORDER_LOG` cannot be diffed (two runs of the same exe already differ at pick 15: arrival timing); the picks come from `MeshQueue::take_next`,
which this slice does not touch.

---

## 6. Licence

- **Now:** PolyForm Shield 1.0.0. The repository says `LICENSE.md` "PolyForm Shield License 1.0.0", and the README: "the
  content of this repository is provided under the Polyform Shield 1.0.0 license by JellySquid".
  - It changed on **2024-04-06** (commit d70c1042, "Change license to Polyform Shield 1.0.0").
  - Before that, Sodium was **LGPL-3.0**: 2020-02-01 to 2023-12; split into GPL / LGPL parts in Dec 2023, then PolyForm.
  - PolyForm Shield allows use, changes and distribution for any purpose **except providing a product that competes with
    the software** (its "Noncompete" clause). "Goods and services compete even when they provide functionality through
    different kinds of interfaces or for different technical platforms".
  - It also requires keeping the licence and any `Required Notice:` lines.
- **Older code under LGPL-3.0:** sodium-fabric releases up to 0.5.8 (early 2024), and **Embeddium** (an LGPL fork of
  Sodium 0.5.8). Nvidium, Sodium Extra and VulkanMod are LGPL-3.0.
- **What it means for us:**
  1. Our project is a renderer for a block game. A port of Sodium's code could be argued to "compete" with Sodium, so
     copying PolyForm-era code is out.
  2. LGPL code would force LGPL terms on the derived files.
  3. Hence the rule already used for VulkanMod, Starlight and the C1 sources (PERF 10, vk0-research): **we study the
     techniques and reimplement them from our understanding in our own Rust code. No Sodium source (Java, GLSL) is copied
     or translated line by line, and no Sodium names or constants are carried over where they are not facts of the
     technique.**
  4. Algorithms and ideas are not covered by copyright. Where a constant is a fact of 1.6.4 or of Vulkan (16^3 sections,
     the quad index pattern), it is ours anyway.
  5. Each SOD slice's decision note names the Sodium concept it follows (attribution) and states "reimplemented, no code
     copied".
- The repository stays private and is not distributed (memory `repo-private`), which further lowers the exposure. The rule
  above stands regardless.

---

## 7. Sources

- Sodium repository (dev branch, read 2026-10-21; files under `common/src/main/java/net/caffeinemc/mods/sodium/client/**` and
  `assets/sodium/shaders/**`): https://github.com/CaffeineMC/sodium
- Licence: https://github.com/CaffeineMC/sodium/blob/dev/LICENSE.md; licence change: https://github.com/CaffeineMC/sodium/commit/d70c1042;
  PolyForm Shield 1.0.0: https://polyformproject.org/licenses/shield/1.0.0
- Releases and their measured claims (0.1.0 ">90 % CPU overhead", 0.4.10 "+20 % entities, glint 300 %, +10 % draw calls", 0.5.0
  "meshing 40-60 % faster, allocation -80 %, culling 25-45 % faster, shared index buffers -25 % bandwidth, render-pass consolidation, block face
  culling, no-error context", 0.5.1 "VRAM / bandwidth -20 %", 0.8 "+7-10 % entities", 0.8.12 "world rendering up to +115 %", 0.9.0 "experimental Vulkan,
  async graph culling"): https://github.com/CaffeineMC/sodium/releases
- Async graph culling and frame-independent task scheduling: https://github.com/CaffeineMC/sodium/pull/2887
- Translucency sorting (BSP trees and heuristics): https://github.com/CaffeineMC/sodium/pull/2016, follow-up https://github.com/CaffeineMC/sodium/pull/2352,
  first draft https://github.com/CaffeineMC/sodium-fabric/pull/1687, author's notes https://hackmd.io/@douira100/sodium-sl-gfni
- Minecraft 26.2 experimental Vulkan backend: https://www.minecraft.net/en-us/article/minecraft-26-2-snapshot-2
- Nvidium (mesh-shader backend for Sodium, LGPL-3.0): https://github.com/MCRcortex/nvidium
- Embeddium (LGPL fork of Sodium 0.5.8): https://github.com/FiniteReality/embeddium
- Sodium Extra (LGPL-3.0): https://github.com/FlashyReese/sodium-extra
- VulkanMod (LGPL-3.0): https://github.com/xCollateral/VulkanMod
- Voxy (LOD, for later): https://github.com/MCRcortex/voxy
- 1.6.4 reference read for the parity notes: `reference/src/client/net/minecraft/client/render/world/WorldRenderer.java` (occlusion queries,
  `renderChunks`, re-sort after 4 blocks), `DistanceChunkSorter.java` (near-to-far, int cast).
