# LOD-LOOK LK-6 plant cards: decisions (agent ada97674, 2026-11-14)

Spec: LOOK-IMPL.md "LK-6" (cards part only; see "Not done"). Base: LK-5 (batch 7), not landed.

- **Setting**: `lod_plants` "Distant Plants", Distant Terrain page, default **off**, Live, needs `lod`, Vulkan only (the lead's brief; the plan's decision 7 said "no switches", the cards are the one
  look change with a real cost so they get one). `MC_LOD_PLANTS=0` forces them off (rig A/B). Off = the old picture: the cards stay in the meshes / arenas (8 B a quad, ~2 quads a plant at level 0, only
  level 0 holds plants) but the cull never draws their run (`CullPass.card_range = 0`), so no draw, no vertex work, no pixel changes. No remesh when the option flips.
- **Mesh** (`mc-lod` `mesh.rs` `cards`): every voxel whose block is a crossed-squares plant (render types 1 and 6: `ClassTable::is_card`, set by `lod_vox::class_table` for `Class::Plant` blocks) gives two 1 x 1 quads,
  face 6 and 7, appended after the six faces (sorted by face). No mesh format change (face 3 bits already hold 6 / 7), no codec / channel / COMPAT change: plants were always in the L0 voxels. Levels >= 1 hold no plants (mip drops them).
- **Table entry word 14** = where the cards start (= solid count when none); face 5 ends there. `CMDS_PER_SECTION` 3 -> 4 (the cards are a 4th run, merged into +X's run when that is drawn too): command buffer 1.5 MB -> 2 MB.
- **Cull**: the cards run is drawn when the section's nearest horizontal distance <= `card_range = focal_px / CARD_P1` (3 px a block: 257 blocks at 1080p / 70 degrees). `CARD_P0` 6 / `CARD_P1` 3 are the plan's constants.
- **Shader**: card geometry per vertex (the two diagonals, 0.5 +- 0.45, facing the eye by swapping the corner order), tile = side sprite of the state (face 2 / 3), no directional shade (vanilla's crossed squares have none),
  no AO, tint from the grass clipmap (tall grass / fern: `lod_tables::tint_kind` 31 meta != 0 = grass, as `color_tint` has it). Cut-out through the foliage path with one layer and `alpha *= card_weight` (hashed, stable).
  Frame `ao.yzw` = focal px, CARD_P0, CARD_P1 (no new lane, uniform size unchanged).
- **Not done (LK-6's other two parts)**: the grass side overlay (needs the tile table's overlay / under layers) and the far plant cover tint (ground meta code in the mips = format bump, plant-map side data).
  The lead's brief named the cards only; the plan's cover tint is the "far band" complement: without it the 128-256 band has neither cards nor tint beyond 257 blocks.
- Side data was NOT extended (plant map byte per column belongs to the cover tint).

Numbers: see the report (`U:/mcwt/reports/agent-ada976740480ee0dc.md`).
