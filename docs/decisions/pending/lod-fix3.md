# lod-fix3 (audit U:/mcwt/reports/lod-b18-audit.md)

Decisions taken where the audit left a choice (no COMPAT / packet / world format change):

1. **H1 cold flag = alpha of the foliage layer of the tint clipmap**, 255 in a cold biome (table slot 7 = SNOW_BIOME), blended over the biome-blend window at
   level 0 and averaged like the grass cover at the coarser levels (so the white fades over a biome edge). The shader samples the foliage layer for every
   foliage top face (level >= 1), not only for foliage-tinted leaves: spruce and birch leaves (kinds 4 / 5, taiga canopies) have a fixed colour and would never
   have read the flag if it hung on `kind == 2` as the audit suggested. The snow strength is `cap * smoothstep(0.2, 0.8, cold)`; the near frost / far white
   cap is the existing one (user decision: near thin frosted top, far full white). `SNOW_BIOME` is gone from `lod.wgsl`.
2. **H2: seed sections of level >= 1 take the plain cut** (the audit's minimal fix): no rise toward a parent the mip rule does not predict. The exact fix
   (signed rise from the resident parent) stays open; seed hills simply pop at the level line as before the morph, not worse.
3. **M3**: `SeedInfo::from_wire` compares the engine version only; the sampler version on the wire is informational.
4. **M4**: `forest_biome` is the one biome per chunk (also for the chunk's own trees and the level 2-3 inner chunks); only chunks Beta touches have none.
   This changes the trees of seed LOD, so **SAMPLER_VERSION 4 -> 5** (cached seed sections are purged once; harmless with M3 against older servers).
5. **M5**: a head turn while zoomed (cone direction only) replans at most every REPLAN_DIRTY and no longer cancels/rebuilds the mesh queue; the factor or
   width of the cone still does both at once.
6. Lows done: L6 (cull: refined node returns 0 at once with the dither off), L7 (snow at the bottom row of an upper child sees the lower child's top row).
   Not done: L8 (only if a playtest shows sparkles), L9 (documented approximation).
7. Screenshots: far canopy pictures use `lod_quality=fast` (a weak-GPU class) for the close framing, plus one at the default `balanced` from 800 blocks up
   (balanced starts level 1 only past ~900 blocks, so a ground-level view has almost no level 1+ forest in frame).
