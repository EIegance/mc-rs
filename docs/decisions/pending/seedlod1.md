# SEEDGEN-LOD S1 (+ the minimal S4): decisions of the builder (2026-11-11)

Branch `worktree-agent-a21b1d93dd1b67932`, plan `docs/extensions/lod/SEEDGEN-LOD-PLAN.md`.

1. **Scope.** `mc_core::lod_seed::Sampler` (S1) and a `SeedSource` (workers, budget, cancel, pause; the core of S4) that feeds the existing cache through
   `LodIngest::seed_sink()`; the view is asked through the unchanged `LodDraw::asks` / `node_landed` (the cache is gated like a server-fed one while the
   source runs). The seed comes from the save (`SeedInfo::from_save`: level.dat seed + generator type, the `worldgen/` active config and bounds): single
   player and LAN host. A dedicated server's client has no seed until `GenInfo` (S3): `LodClient::set_seed_info` is the hook for it. No packet, no
   COMPAT bump in this slice.
2. **The Deep (y < 0) is not made** (plan 2.9): its rows are absent. The tests include a tall world with a Deep and assert the rows >= 0 equal the
   voxelized generated chunk and the rows < 0 are absent. Slice S7 makes them.
3. **L1 = the mip rule over four L0 nodes** (`mc_lod::mip::downsample`, exactly the Real chain); **L2 and up = heights only** (`corner_tops_cols`, the
   whole grid `corner_tops` for configs whose density reads its surroundings), sampled at the voxel's corner (L2) or middle (L3+), biome top / filler
   blocks, sand on the floor of shallow water, snow layer (id 78, a full cube) on cold ground, ice on cold water, water fill height in the meta nibble.
   An approximation; the surface rules of custom biomes (RuleSet), strata and formations are only in L0/L1.
4. **Freeze (snow / ice) at L0** follows the population rule per column (temperature <= 0.15, precipitation height, block that blocks movement /
   opaque cube under the layer); trees are not made, so snow lies on the terrain.
5. **Real wins** (plan 2.5, without the per-chunk real bit): `commit_l0` over a Seed section writes `Mixed` and keeps the seed's other quarters; the
   seed over a Real / Mixed section fills only voxels that are exactly open air with biome 0 (`voxel::OPEN_AIR`, what an unexplored part holds) and never
   replaces a real voxel; a mip (`downsample_over`) keeps the base's seed voxels where its children leave `OPEN_AIR`. Edge case accepted: a real open-air
   voxel over an ocean (biome 0, sky 15) is indistinguishable from an unexplored one and is filled with the seed's air there (the same air).
6. **Coverage skip:** a node is judged by its lowest row (bedrock is in every column): a seed section of the current stamp, or real sections with no
   open-air voxel in their lowest layer, are `Full` (answered, nothing generated); real sections with open air are `Partial` (generated, merged).
7. **Thread priority:** below normal (`SetThreadPriority(-1)` on Windows, `nice(5)` on Linux), no new crate. The 3 s pause after a join comes from the
   source's `pause`; the "above the fill gate" pause is exposed as `SeedSource::set_paused` but not wired to `fill_gate.rs` yet (the gate is
   perf-layer code with no public "chunks are streaming" signal).
8. **Settings:** `lod_seed` (Graphics > Distant Terrain, on, needs `lod`) and `lod_seed_threads` (Performance > Chunk Loading, Auto = cores / 4 clamped
   1..6, manual 1..16, Live). LOD itself keeps its default (off).
9. **Not done here (plan slices):** GenInfo / blobs (S3), the stamp-keyed folder for servers and not wiping `client-built` (S4 rest), blending with
   frontiers, Beta regions, structures and trees (S6), deltas (S8), server-built opt-in (S7), determinism harness on 1/2/8 workers with hash tables (S2).
