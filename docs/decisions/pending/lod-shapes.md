# LOD-SHAPES (branch lod-shapes): slabs and stairs lower than a cube in the near LOD (item 8 of lod-look-audit-1124)

- **What.** A lower half slab (stone 44, wooden 126 and the backports' slab rows, meta bit 3 clear) is 8/16 of a block high at LOD level 0, an upright stair (every `StairsBlock`, meta
  bit 2 clear) 12/16 (the mean height of its top: a full step behind a half step; "dominant half" would be 8/16 or 16/16). An upper slab and an upside-down stair stay cubes
  (their top is full: what the far view sees). Double slabs are cubes as before.
- **How (no shader, no quad or store format change).** The V2-4 / LOD-PT0718-A fill-plane path that the snow layers use: `lod_vox::class_table` marks the ids `Class::Opaque` + a `Shape`
  (new two bits of the `ClassTable` cell, `mc-lod/voxel.rs`); `section::derived_fill_l0` gives the voxel its fill (`SLAB_FILL` 128, `STAIR_FILL` 191); `surf::enabled` turns the surface
  quads on for a level-0 section that holds (or touches) a shaped block (`enabled` now takes the table); the mesher's existing `drop` / step walls (`surf_byte`) lower the top and
  keep the wall of a full neighbour above a lowered slab. The mips take the mean of the children's fills, so level 1+ built from now on lie lower over a slab roof too.
- **Class change.** Slabs and stairs were `Translucent` (cubes that hid nothing); now `Opaque` like snow layers and cacti (they are the ground from far away). Only the mip rule sees
  this. Stored mips of an existing LOD cache are NOT rebuilt (no `FORMAT` / `SAMPLER_VERSION` bump: level 0 is read from the stored voxels with today's table, so it is right at once;
  a mip over a village changes the next time one of its chunks is re-ingested). A bump would rebuild every user's whole cache for a few village mips: not worth it.
- **Panes, bars (not changed).** They already draw as cut-out tiles (the glass / iron-bars sprites have transparent texels, `FLAG_HOLES`) and their top face is the pane's thin edge
  sprite, so they read see-through; a "thin" geometry needs the neighbour connections (panes have no orientation meta), i.e. a mesher change. Fences / walls stay posts (LOD-PT0718-B).
- **Not done.** Upper slabs / upside-down stairs as lifted bottoms (the mesher has `lift`; the down face would float), a 2-step stair top, fence rails.
