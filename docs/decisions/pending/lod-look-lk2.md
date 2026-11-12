# LOD-LOOK LK-2 (tile array, tiers A/B/C) - decisions

- No new setting; no cache / COMPAT change: LK-2 adds no quad bits (LK-1 used bit 28 FLAG_WATER_TOP only), no packet, no format. The tile table words changed
  (word 0 is the layer now, was the atlas position), but they are built on the client at every start.
- Layer = tile index (tile 0 unused); layers past the device's `maxImageArrayLayers` draw their mean (edge 0). Layer edge = largest sprite edge, power of two, capped 64.
- Hole texels carry the tile's mean colour; level-0 alpha is binary coverage (>= 26/255, vanilla's `a > 0.1`), except tiles with no hole and some partial alpha
  (water, ice): their alpha is kept (0.70 for water).
- Tier C weight uses the SHORTER axis of the pixel footprint (`min(|dx|,|dy|)`), the noise cell size the longer one: the near ground seen at a grazing angle
  stays textured (the spec's single `max` would switch the whole near ground to noise at low camera angles).
- Anisotropy of the filtered sampler is a fixed 4 (not the terrain's option): the LOD is always filtered at distance; a user option would need a sampler per value.
- Animated layers: `LodDraw` runs its own `AtlasAnimator` (its own phase, not the terrain's): LOD water is not in step with the real water. Layers are rewritten in
  the next `prepare` through a per-frame-slot staging buffer (2 MiB; a full buffer drops the update, the next frame change retries).
- `DrawParams::mip_levels` (the terrain's `mipmap_levels`): with mipmaps on the real chunks are filtered, so the LOD has no point tier.
- Noise: the cell hashes a texel of the tile's 4 x 4 mip at every cell size (the spec's coarser mip per cell size made the noise vanish at 1 px a block: luminance
  std 4.7 in the unit scene); intensity 1.0, TIER_A_RATE 2, BIAS 0.5 kept (the start values). Dev-only env knobs `MC_LOD_NOISE`, `MC_LOD_TIER_A`, `MC_LOD_BIAS`,
  `MC_LOD_ANISO` (read once) for LK-8's tuning; the defaults are the shipped look.
- Measured (view 32, ring 4): texture std ratio L/T 0.43-0.86 -> 0.64-1.04 at 64-128 blocks and 0.64-0.83 -> 0.79-0.88 at 128-256 (the rest of the gap is plants,
  AO, grass sides: LK-3/5/6); 256-512 stays 1.4-1.6 (LOD has no fog / haze yet: LK-7); dE unchanged; pan shimmer 27.6 vs truth 26.1 (before 24.1).
- GPU `#gp_lod`: 4k proxy 0.38 -> 0.40 ms (+0.02, budget +0.15); 1080p RTX 0.38 -> 0.46 (+0.08, budget +0.02: over; the RTX is vertex / ROP bound there). Another
  agent's game ran on the GPU during these runs.
