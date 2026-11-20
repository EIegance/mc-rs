# lod-loadin (2026-11-19): LOD load-in

User rule (2026-11-19, recorded in docs/extensions/lod/LOOK-PLAN.md answer 6): near LODs are invisible until resolved to more than big blocks; coarse nodes only far away.

1. **Causes of the giant blocks / 34 s.** (a) the GPU walk drew a ready coarse ancestor (up to level 5, 32-block voxels) over ground whose level-0 children were not
   resident. (b) On a warm cache the whole load was capped by `MAX_UPLOADS = 32` meshes a tick (640 sections/s, mesh workers idle). (c) the mesh queue put every ancestor of the
   whole plan before any leaf, so the near leaves waited for the far chains.
2. **Fix.** `CullPass::too_coarse` / `lod_cull.wgsl too_coarse`: a node that is not accepted for its distance draws nothing as a stand-in unless it is at most one level
   coarser than the distance allows AND level >= 3 (so levels 0-2 never stand in; at the default quality that is the whole 1280-block range). `prio_of` orders ancestors by
   nearest distance with the leaves (`MC_LOD_LOADIN=0` = old order); `MAX_UPLOADS` 128 (time 2.5 ms and 3 MB a tick still cap it).
   Measured warm cache, RD12 plains: time to detailed 34 s -> 9 s.
3. **Black cut-away at the real-chunk edge (fixed):** the first build showed the outer real chunks' underground side faces through the hole for ~5-8 s, because a leaf waited for
   every sibling of every ancestor (the whole 1024-block tile). Now `CullPass::refines` / `lod_cull.wgsl` split a `too_coarse` node without its children: ready leaves draw at once (fill from the edge outward).
4. **Snow (item 3).** In 1.6.4 the population's snow rule is `biome_at(x, y, z).temperature <= 0.15` with no height term (checked `populate::snow_and_ice`, `can_snow_fall`,
   `can_freeze`): the sampler's column-biome rule already matches it, and the saved world80 holds snow exactly in its taiga (probe `lodload_probe.py`); at the y110 camera
   LOD and real chunks both snow in the same taiga (`snowdiag-*`). The survey's y70 difference is not data: far trees beyond the taiga are jungle in both, the LOD trees/hills
   show over the ridge and the far-canopy snow whitening is the shader's (lod.wgsl, lod-look-2's area). The one real height rule of this project is the vertical band
   biomes (WG-E1): the sampler dropped the cells (`take_band_cells` discarded) so cold bands (snowy peaks) were not frozen and warm bands under a cold column were.
   Now `Sampler::freeze` reads the cell's climate at the snow / ice block like `World::biome_at` (test `a_cold_band_freezes_at_its_height...`). The stamp of a world with band
   rules changes (its seed sections rebuild); vanilla worlds unchanged. Not done: far levels (>= 2) still use the column biome (no cells at the sampled spacing).
