# LOD-SEAL (branch lod-seal)

Slice LOD-SEAL of `U:/mcwt/reports/lod-0721-diagnosis.md` (symptom a, fix A).

- Seal walls: `mc-lod/src/mesh.rs skirts()` keeps the hidden border wall of EVERY solid voxel next to a solid voxel across the border (was: the exposed top two of
  its column), as the side's skirt run; drawn only when `skirt_open` (the renderer is unchanged in that rule). `MC_LOD_SEAL=0` turns the seal off (A/B only; default on,
  no registry setting: it is a fix of the look, not an option).
- A sealed (non-exposed) wall gets light = open sky (0xF0) and the plain skirt marker, so a deep wall merges (a flat stone side = 1 quad). The exposed two keep the
  old light / marker. Choice: the picture of a missing node's neighbour is a lit grey cliff, never black.
- Skirt counts: 16 bits a side in two table words (15: -Z/+Z, 16: -X/+X); `ENTRY_WORDS` 16 -> 17 (`lod.wgsl vs_indirect` `slot * 17u`, `lod_cull.wgsl ENTRY`).
  The old 255 cap is gone (a side holds up to 1024 quads).
- A buried section now has quads (its four seal walls): it takes a table slot. `render-vk lod/mod.rs upload`: a seal-only section takes no AO side data and is not
  uploaded when 7/8 of `MAX_SECTIONS` slots are in use (sections with real faces keep their slots). Open: the real slot / side-arena numbers on a big view (see report).
- No mesh format change (same quads, same packing); meshes are not cached on disk, so no cache version bump. No packet / block / world change: COMPAT unchanged.
- Not done here: LOD-SKIRT-TRUTH (skirt_open from the walk's kept set).
