# LOD F3: the column mesher and the far shader path (slice 8 of PT22-PLAN.md)

Code: `crates/mc-lod/src/colmesh.rs` (mesher + quad layout), `mesh.rs` (`columns_enabled`, the three renderer entry points `mesh_section_cut` / `_cut_plane` / `_morph`
mesh a level >= 3 section from its column plane; `mesh_section`, the plain voxel mesher of tests / tools, is untouched), `mip.rs` (`plane_reach`),
`render-vk/shaders/lod.wgsl` (`colq` path, `column_keep`), `render-vk/src/lod/look.rs` (`column_keep` mirror). No setting (PT22: the far approach replaces the far voxels);
`MC_LOD_COLUMNS=0` is the A/B knob (voxel quads as before). No `COMPAT` bump: no format, packet or channel changed (the quads are client-side).

Decisions the plan left open:
- **Quad layout.** A column quad is the same 8 bytes with flag bits 28 AND 29 set (a voxel quad never has both). Heights are whole blocks / `height_unit(level)` (1 block at
  levels 3-4, 2 / 4 / 8 at 5 / 6 / 7) in 10 bits: an up face holds its top, a side face its bottom and top (so a section's full height always fits). x / z / w as for voxel quads; no
  down faces (nothing sees them from the ground). `colq` is a flat varying in the shader; skirt / cut flags live in the (unused) block-light nibble of the light byte; a column
  quad's biome byte is a height, so the shader forces biome 0 for it. `mesh::is_skirt` knows both layouts.
- **Exposure.** A segment's side shows where the neighbour column does not cover it: ground is covered only by ground, leaves by ground or leaves, water by ground or water, other
  translucent by ground or itself. An absent neighbour section is open sky (full wall), except water (no wall: only its top, as the voxel mesher). A top is hidden by the ground /
  leaves segment resting on it (also across the section's top edge), so a canopy that rests on the ground hides its top, a floating one shows it.
- **Seams.** Cut walls (levels <= 4, columns on a chunk plane): the part of the wall the plain mesh hides, down two voxels below the lower top, flagged for the cover mask (same rule
  as the voxel `cut_wall`). Skirts: every hidden border wall of the ground against the same-level neighbour section, sorted last per side (same table as the voxel skirts).
  Other kinds / interior columns get none.
- **Water** tops are whole blocks in the plane; the shader lowers a column quad's water top edge by 1/9 block in the water pass (the real water's 62.889).
- **Hard swaps** (user answer). `column_keep` (shader + `look::column_keep`): a column quad drawn as the fade copy of level >= 4 (children are columns) is never drawn (the vertex
  stage also collapses it, no fill cost); the child role always keeps its pixels. A level-3 fade copy stands over voxel children (level 2) and keeps the Level Blend pattern: the
  crossfade stays for voxel levels. The swap ghost / newcomer pair of a column level is a hard change too (the ghost is a fade copy). The cull and its roles are untouched.
- **Flat colour / no grain.** Level >= 3 voxels already take the tile mean (`FLAT_SCALE`); column quads skip `far_variation` (no luminance grain), keep the leaf fill-quartile darkening
  (the canopy is its own darker segment). Bright ground is never dimmed (SHADE).
- **Remesh reach.** `pyramid_reach` adds the neighbours across a side whose border columns of the plane moved (a plane change without a voxel change reached none before).
- **Open (not done):** the disk mesh cache of another slice keys meshes by a "mesher version constant": it must change with this commit (the cache is not in this branch). Far
  voxels are still stored and shipped (F2 decision); dropping them is a later slice. Level 3 keeps its voxel children's crossfade, so a level-3 fade copy is the only dithered column quad.
