# LOD-PT0718-A: playtest 0.7.18 LOD notes L-a .. L-e (branch lod-pt0718-a)

- **L-a holes near the real chunks (rivers, shores, desert edge).** Cause found in code (cover mask), not in the LOD mesher: `cover_columns` hid the LOD over every column in which the exact
  renderer had *any* mesh (`WorldRenderer::column_meshed`). A column whose ground spans two section rows (sea level 63/64 = shores, river banks, dunes on a row boundary) had a mesh as soon as
  one row was compiled; the other row's ground was a hole (LOD hidden, real not there yet; the empty compiled sections below show the clear colour). Fix: the `meshed` predicate of the
  LOD draw also needs `MeshQueue::column_compiled_to(cx, cz, top row of the chunk's highest non-empty section)`: every section up to the terrain's top compiled. A column of the
  window whose chunk is gone keeps the old answer. Cost: the LOD shows over the real column a few ticks longer while it compiles (z-fight of the same ground, as before for unmeshed columns).
- **L-d snow.** The near levels (level 0) drew a snow layer (id 78, `Class::Opaque`) as a full cube (on ground and on canopies); the mips from level 1 already drop snow over leaves and the shader frosts
  the tops. Fix: level-0 fill is derived (`section::derived_fill_l0`): a snow layer is `(meta & 7) + 1` eighths, and `surf::enabled` turns the V2-4 surface-true top / step wall machinery on for a level-0
  section that holds or neighbours snow. Nothing stored (no plane at level 0), no cache bump; the mip's children fill now follows the real height (level-1 ground under snow is as high as the real surface).
- **L-b / L-c colours.** The colour tables already read `client_bands` like the real renderer (checked: `tint_color` = `biome_tint`, same blend). What differed: the real chunks tint a block by its
  **3D band cell** at the block's own y (`biome_tint_at`), the LOD used the column biome everywhere (voxelizer, seed sampler, and the clipmap's real-chunk feed). Now a voxel in a cell whose id the client has
  a definition for carries the cell's id (`lod_vox::ChunkSnapshot`, `lod_seed::column_with` with the config's bands), and the clipmap feed takes the cell of the top block (`lod_vox::tint_biomes`). A world
  without band biomes is untouched (no cells: same bytes). Seed stamp of a world with bands +2 (rebuilds its seed sections). NOT verified on a real content pack (the bench world has no bands): this is
  the cause I could find by comparing the two code paths; a pack whose custom surface biome colours still differ needs the pack to look at.
- **L-e well.** NOT reproduced; no code change. The bench world has no village (seed 4242, 512 blocks), so no picture. Checked in code: fence 85 = `planks_oak` (no id / meta mixup), the face
  table is built per (id, meta, face) from the block render table, a coarse face takes the light of the voxel in front of it (not the mean light of the group), the roof top is bright at every level.
  Test `a_village_well_has_no_dark_or_foreign_faces_at_any_level` (the well through voxelizer, mips and mesher at levels 0..3): only cobblestone, fence, gravel, water; roof tops bright. The 'soul-sand
  dark corners' may be the posts' faces under the roof (dark in the real world too) or a resource-pack texture: needs the user's world / pack to look at (world + camera of the well).
- **L-a evidence.** The rig (static and 20 blocks/s flight over the bench world's river valleys, RD 12) shows no holes before or after on this machine (chunks mesh too fast to catch the half-meshed
  column); the fix is by the code path above, with a unit test (`a_column_is_compiled_to_a_row_only_when_every_section_up_to_it_is`).
