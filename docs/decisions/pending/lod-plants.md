# LOD seamless slice 5: real plants past the seam + texture filter match (branch lod-plants, 2026-11-16)

Spec: `U:/mcwt/reports/lod-seamless.md` slice 5, user answer 2026-11-16 (real plants in the first ~96 blocks of LOD, grass tint beyond; Distant Plants default ON).
Base: `lod-seam`. The LK-6 cards (branch ada97674, cherry-picked unchanged, 5 commits) are the plant geometry; this slice changes their range, default and look.

- **Setting**: `lod_plants` "Distant Plants" default **on** (was off), Live, needs `lod`. Off = no cards drawn, no cover tint (the old picture). The tooltip says "real plants on the first stretch".
- **Band**: from the real chunks' edge, not from pixel size. Cards have full weight up to cover radius + 64 blocks (Chebyshev from the camera), fade (hashed) to 0 at + 96;
  the cull drops a section's card run beyond that (`look::band`, `CullPass.card_range` is now a Chebyshev distance in blocks, was a squared Euclid range from `focal / 3 px`).
  The radius is the mean distance from the camera to the four sides of the plan's cover (exact for the usual centred square; no cover: measured from the camera).
- **Real placement**: plants are the L0 voxels the server's chunks hold (the ingest keeps every plant voxel), tall grass with vanilla's position jitter (the nibbles of the
  `tesselate_cross_world` hash, computed by the mesher from the world block and carried in the card's free w / h / biome bits; no format change, no COMPAT bump).
  Seed-built land has no plants until the seedgen population slice (V2 answer 2: "real vanilla population near"); that is a separate item.
- **Grass tint beyond**: the grass top mixes toward the tall grass tile's mean colour x the grass tint by the column's plant cover, with the smoothstep that fades the cards
  (so cards x (1 - w) + tint x w). Cover comes from the biome, not the world: `lod_tables::plant_cover` = min(0.03 x the decorator's tall-grass attempts, 0.45) (plains 30 %, forest 6 %,
  jungle 45 %), table slot 6 of each biome row, carried in the **alpha byte of the grass tint clipmap** (blended like the colour). No per-column cover of the real data and no mip
  format change (the plan's ground-meta code would clash with the mip-rules FORMAT slice); a plains patch without grass shows the tint all the same.
- **Texture filter**: with the terrain on vanilla's point sampling (mip levels 0) the LOD point-samples (tier A) up to the band's end instead of going trilinear at `rate > 2`;
  beyond it the old rate rule. With mips on nothing changes (bias 1.0, as the terrain). `MC_LOD_POINT=0` turns the point stretch off. NOT matched: the terrain's anisotropy setting
  (the LOD sampler keeps 4 taps, hardware) and grain (tier C starts at 3 px a block = 257 blocks at 1080p, so inside 2 x the seam only for radius < 128 blocks; the user's V2 answer 4 is "grain below 3 px").
