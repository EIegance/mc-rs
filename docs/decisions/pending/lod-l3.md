# LOD L3 - decisions (2026-11-04)

Slice L3 of `docs/extensions/lod/PLAN.md`: the first drawing. No wire change (COMPAT stays 13), no registry rows changed (the L1 rows are read:
`lod`, `lod_distance`, `lod_quality`; `lod_fade`, `lod_fog` are not read yet - L4). Single player, Vulkan only, overworld + End.

1. **CPU selection and CPU culling, direct draws.** The brief asked for a GPU-driven pass; the plan puts that in L4 ("GPU node selection + HZ occlusion +
   indirect count draws") and L3 says "CPU node selection first". So L3 = `mc_lod::select` (quadtree of column nodes, CPU, on a worker), a frustum + range
   cull on the CPU per pass and one instanced draw per section (6 vertices x one instance per 8-byte quad, per-section push constants). 1-3 k draws a
   pass; the arena layout (quads in host-visible 8 MiB blocks, sub-allocated, frees held back 4 frames) already fits an indirect-count pass later.
2. **Where the code is:** mesher `mc-lod/src/mesh.rs`, selection + resident bookkeeping `mc-lod/src/select.rs`, the pass `render-vk/src/lod/` +
   `shaders/lod.wgsl` (reached through `Terrain::lod()`, it samples the terrain's atlas), the client's view `client/src/lod_render.rs` (workers, budget),
   the block tables `lod_tables.rs`, the glue `lod_draw.rs`. Hooks: `vk_terrain.rs` (the opaque LOD draw after the real opaque pass, the water one before
   the real translucent pass), `game.rs` (fog, far plane), `remote.rs` (`lod_tick`).
3. **Quad = 8 bytes** (layout in `mesh.rs`): voxel xyz 5 bits each, w-1 / h-1 5 bits, face 3, state 16, light 8, biome 8 (0 for an untinted face, so
   untinted quads merge across biomes). Greedy per face direction and slice; key = state + light of the voxel in front + biome.
4. **Which faces:** opaque shows to any non-opaque neighbour; translucent (leaves, glass, ice) to a non-opaque neighbour of another block id; water
   (own list, blended pass) not to water. Plants have no faces (dropped from L1 by the mip rule; **not drawn at L0 either in this slice**). A missing
   neighbour section is open sky: boundaries between levels are walls (no cracks), at the price of hidden faces.
5. **Look:** the block's own atlas tile, tiled once per block (world-space), nearest texel (the atlas has no mips by default), blended to the tile's
   average colour as a texel gets smaller than 1-3 pixels (no shimmer); cut-out tiles (leaves) lose their holes the same way. Vanilla face shade
   (1.0 / 0.5 / 0.8 / 0.6) x the game's lightmap by the voxel's sky/block light; no AO. Tints: grass top, oak/jungle leaves by biome colour map, spruce
   and birch leaves fixed, water white (swamp 0xE0FFAE). Water alpha 0.75 flat. Animated water/lava show the atlas' current frame for free.
6. **Level choice:** a column node is drawn when its voxel (2^L blocks) is <= `lod_quality` px at its nearest point (focal = 1080 px / 70 deg);
   Balanced 2 px = Voxy's default (64 px per 32-voxel section). So L0 reaches ~770 blocks, L1 to ~1540 (the plan's "180 L0 + 300 L1 ..." section
   counts were optimistic; measured numbers are in the report).
7. **No hole, no flicker:** a new node replaces the sections over its ground only when all its sections are resident; out-of-range / under-the-cover
   sections go with the next plan. Brief overlaps of two levels are possible while a coarser node is replaced by only some of its finer ones (no depth bias).
8. **Cover (far ring kept as the exact band):** a bit per chunk column (window 256 x 256 chunks round the player, 4 Hz) set where the renderer has a
   mesh (`column_meshed`); LOD fragments over those are discarded. The selection drops nodes wholly inside the window cut to the server's served
   radius. The far ring is unchanged (its chunks are ordinary loaded chunks, so they cover their columns). Whether LOD should replace the ring is NOT
   decided: the numbers need a real GPU (lavapipe figures are indicative only).
9. **Fog / far plane (not vanilla):** once >= 4 sections are resident the real chunks' fog ends at the LOD distance and starts at 75 % of it, the far
   plane reaches 1.2x; it switches in one step (L4: `lod_fog` choice, an eased start). The sky's own fog keeps the render distance.
10. **Threads:** `lod-plan` (1) selects and asks the store which sections exist, `lod-mesh` (2) reads, decodes and meshes, `lod-tables` builds the
    block tables when the atlas changes. The frame thread: change notes, hash-map bookkeeping, <= 6 meshes / 1 MiB handed over a tick, the mask at 4 Hz;
    uploads and removals go through the emulator's stream (`render_vk::emu`), so the render worker's pass never blocks the game thread.
11. **Tests:** mesher (11), selection + layers (8), view with a recording target (6, including thread names, the upload budget, replacement without
    a hole), tables (5), the pass on a device with validation on (5: texture, cover cut, water blend, culling / levels, fog), a world generator shot test
    (`lod_shots.rs`, only with `MC_LOD_SHOT_DIR`).
12. **Measured (Azure, lavapipe = software, indicative only; seed 1234567, 161 x 161 chunks voxelized in 28 s on 14 threads, 33 MB cache):** 80 chunks at
    Balanced = 2848 nodes, 6856 sections (L0 5426 / L1 1430), 4.6 M quads = 36.7 MB (budget 256 MB); 2033 of them in view (1.33 M quads); fill 6.1 s on
    2 mesh + 1 plan worker; pass record 9.7 ms CPU (2033 draws, on the render worker), meshes of 32 chunks 2.4 s. About 590 quads a section: hidden cave
    faces are meshed too (an unlit-face cull would be unsafe at cave mouths; occlusion is L4). Real-GPU ms and the far-ring-vs-LOD decision (user answer 3)
    are NOT measured: need the PC GPU / a weak iGPU (L12). Pictures: `U:/mcwt/reports/lod-l3-shots/` (`lod32.png`, `lod80.png`, `lod80_seam.png` with the
    real chunks' square cut out, `unit/*.png`); the atlas in them is synthetic (flat grained colours per sprite name), the look with the game's textures is
    untested here.
13. **Not done / L4:** GPU selection + indirect-count draws + HZ occlusion, fade-in, `lod_fog` / `lod_fade` rows, eased fog switch-on, plants at L0,
    Smooth Skies, servers (L5), seed LOD (L6+), the End needs a look (class table and fog are shared with the overworld).

