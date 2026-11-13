# LOD-LOOK LK-3 foliage: decisions (agent ac5b878b, 2026-11-11)

- **Hardware alpha-to-coverage, not the terrain's sample mask.** The spec says "the terrain's F2 rule"; the terrain does the per-sample test with
  `SampleMask`. The LOD pass uses `alpha_to_coverage_enable` in the opaque layer's pipeline when `samples > 1` (entry point `fs_a2c`, no extra
  uniform): the foliage outputs its layered coverage as alpha, every other pixel outputs 1. Side effect: leaf pixels write alpha < 1 into the covered
  samples of the multisampled colour attachment (nothing after the pass reads that alpha; FXAA / SMAA keep it as is).
- **The foliage flag is a tile flag (bit 2 of the tile table word 3), not "has depth bits".** A quad cannot tell leaves from glass by its depth
  field (0 = depth 1 for every other face). Leaves tiles get `FLAG_LEAVES`; only cut-out leaves tiles take the foliage path, other cut-outs keep the
  coverage > 0.5 test.
- **Fast graphics:** `lod_tables::build(.., fancy)` takes the opaque leaf sprites (as `BlockRenderer::sprite` does when culling is off); they have no
  holes, so the cut-out flag is not set and the leaves are solid exactly when the real ones are. `DrawArgs` carries `fancy`; the tables rebuild when it changes.
- **Hash salt carries the level** (`face | 0x100 | shift << 12`): the two blended levels of `hashed_threshold` would otherwise hash the same cell
  value (both 0 near the origin) and correlate.
- **World texels for the hash** come from a flat per-quad `anchor` (the quad's minimum corner in world blocks along the face axes, exact integers)
  plus `uvb`: no float rounding at block borders.
- **Mip fill:** leaves of one block id and type (`meta & 3`) are one candidate whatever their decay flags / fill codes (one vote per type); a uniform
  group of eight level-0 leaves clears meta bits 2..3. Fill applies only when the winner is leaves and not the water-keeps-surface case.
- **Format:** `mc_lod::codec::FORMAT` 2 -> 3 (client cache and server store rebuild), `mc_update::COMPAT` 28 -> 29 (server sends sections to clients).
- LOOK-PLAN's T2c (leaf average including holes) is dropped as LOOK-IMPL says: the holes are drawn, the colour is the leaves' own.
- **Tuning (round 2):** layer scale K 0.1 and hole shade 0.6 (`tiles::LEAF_K` / `LEAF_DARK`, frame lanes `camf.w` / `cam.w`, env `MC_LOD_LEAF_K` / `MC_LOD_LEAF_DARK`).
  K 1 closed the canopy (foliage std L/T 0.74 / 0.71); the shade brings dE from 7.8 / 8.9 to 6.5 / 6.3 (the real interior leaves are darker). The aggregate canopy sky
  fraction cannot reach the truth by alpha: under 256 blocks it equals the truth per band, the 256-512 band is the truth hazed into the sky colour (LK-7).
