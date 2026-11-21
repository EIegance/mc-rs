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
- **L-e well.** Not reproduced: the bench world has no village and the cobblestone / fence / slab block -> tile table checked (fence 85 = planks_oak, no id/meta mixup). See the report for the
  diagnostic test `a_village_well_has_no_dark_or_foreign_faces_at_any_level`.
