# lod-skirts (slice 2 of lod-seamless: skirts at LOD level borders)

Reused from branch lod-v2-1 ONLY: the mesher `skirts()`, the cull-table word 15 / draw-rule (`skirt_open`, `skirt_sides`, `skirt_mask`, `face_runs`), CMDS_PER_SECTION 3 -> 5,
the AO skip. Not taken: the shader fluid-wall discard, water band, shore mip rule, localized AA (`lod_seam_aa`).

1. **Marker = the biome byte of word 1 (0xFE, `mc_lod::mesh::SKIRT_BIOME`)**, not v2-1's word-0 bit 29: that bit is the cut wall (`FLAG_CUT`) on this base and word 0 is full.
   The shader maps the byte to biome 0 and skips the AO. The client's mesher says "untinted" for every face, so the biome byte of ordinary quads is 0 anyway.
2. **Skirt and cut wall overlap** on a section border (both keep the hidden wall): two coplanar identical quads where both are drawn; harmless (same shading), +<= 2 quads per
   exposed step column. The cut wall keeps its own "front column is real" test; the skirt is drawn by the neighbour rule only.
3. **Open rule** is v2-1's (`!node_has || coarser || finer`): open whenever the neighbour is drawn at another level, resident or not (the lod-seam diagnosis' correction).
4. Not done: birth fade / dithered band on the skirts (LK-7 a/b), the water seam. No setting (same picture elsewhere; skirts are hidden inside the ground).
5. Not checked on a GPU here (no local build): the coordinator's shot of 61 (x~695 y~650-720, x~1620 y~540, x~1650 y~620) decides.
