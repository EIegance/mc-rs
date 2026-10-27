# WG-C2b: surface materials across the blend seam (decisions)

- Code: `mc-core/src/overworld/blend_gen.rs` (`BlendPlan` beach / rules / top_hint, `SurfaceBlend`, `beach_at`, `hint_blocks`),
  `overworld.rs` (`build_surfaces_ext` takes a `SurfaceBlend`). Harness: `Thresholds.seam_top` / `straight_top`, two "worst" lines.
  No setting (blending runs only with a frontier). Far chunks unchanged (tests: byte-identical, goldens).
- **Cause (found with a seam dump):** the WG-C2 beach rule made every ground within 2 of the sea sand over the whole zone (`w > 0`),
  including the first new column next to an old grass coast: 87 of 288 seam pairs grass -> sand (30 %). It was not a biome or depth
  mismatch (the first new column already has the old biome and, for exact continuation, the old terrain).
- **Beach:** now only where `4 w (1 - w) > 0.35 + 0.3 * noise` (the biome dither's noise): never at `w = 1` (old coast stays) nor at
  `w = 0` (new coast stays), always near `w = 0.5`, ragged in between. Constants `BEACH_BASE` / `BEACH_DITHER` are mine. Not tied to the
  sea level difference: an old and a new coast at the same sea level also get a sand stretch in the middle of the zone (sea+30 and
  more-mountains look alike). If that is unwanted, scale by `min(1, |old_sea - new_sea| / 4)`.
- **Surface rules:** columns the old side wins (same condition as the biome dither, `old_biome != none && w > 0.5 + 0.2 n`) use the old
  config's `SurfaceConfig` (depth_div/base/rand, bedrock thickness, shore band, ice temperature). The depth noise scale stays the new
  config's (one noise table). With equal surface configs (all presets) nothing changes.
- **Proxy neighbours** (old chunk blended / unknown engine): the old chunk's top block (blend summary `top_block`, nearest column, 4-block
  grid) is carried into the columns the old side wins (`hint_blocks`: sand/gravel -> same filler, grass/mycelium -> dirt, dirt, stone,
  other -> biome filler). Applied only with a proxy; exact continuation needs none. Only ids < 256.
- Snow / ice: ice at the sea level follows the (dithered) biome temperature already; snow layers are decoration and follow the biome.
  Nothing extra.
- **Result** (84-case matrix, seam top-block share, blended): worst 100 % -> 5.8 %, mean 29.9 % -> 1.7 % (inside one side ~1.5 %; the
  vanilla control's ragged frontier 5.8 %, i.e. the floor). Longest straight top-block line 149 -> 32 (control 32). Height metrics
  unchanged (seam p95 1, max 39, p95 excess 0, biome line 9, water 0), lowest score 73.3 -> 75.4, cost <= 1.86x (noise; limit 2.0).
  Thresholds: `seam_top` 0.08, `straight_top` 40.
- Reports: `U:/mcwt/reports/blend-quality-wg-c2b-agent-ab9a13a41f3dea871/{before,after}/report.md`; PNGs `png_before` / `png_after`
  (`s987654321_more-mountains_edge.png`: the sand band at the old chunks is gone).
