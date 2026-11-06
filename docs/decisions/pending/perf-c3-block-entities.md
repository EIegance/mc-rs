# C3: block entity list and skip

- **No registry row.** PERF-ENT-FARM's skip has none (env `MC_ENTITY_SKIP`, default on with the perf layer, off in the faithful
  build; `set_skip_suspended` for the differential gate). The hidden-block-entity skip shares that switch (`occlusion::skip_active`),
  so `MC_GFX_DIFF=entity_skip` covers it. The list part follows `draw_lists` / `MC_BE_LIST_CACHE`. A row can be added if wanted.
- **Skipped when hidden:** chest, ender chest, sign (renderer restores all GL state; the sign leaves the current normal, replayed with
  one `Normal3f`). **Not skipped (still dry):** skull (its renderer leaves culling off and alpha test on); every other kind is never judged.
- **Index:** per-column lists kept by the PERF-3 stamps (no chunk-map epoch: `ChunkMap` is a plain `HashMap` alias, an epoch would touch
  every insert/remove site). Columns beyond 64 blocks (256 with a beacon) are not visited; `update_chest_shapes` hands its list to
  `render_all`; the signature walk runs once per frame instead of three times.
- The lightmap coords / colour of the last skipped block entity are still set after the loop (state a drawn one would leave).
- Flight recorder counts: `#be_drawn`, `#be_dry`, `#be_skipped`.
