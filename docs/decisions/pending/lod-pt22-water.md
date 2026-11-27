# LOD-PT22-WATER (slice 4 of PT22-PLAN, L10) - decisions

- Water and ice sprites are **world tiles** (tile flag bit 3, `lod_tables.rs` `FLAG_WORLD_TILE`, ids 8, 9, 79): the shader tiles them once per block at every
  level (UV in blocks, gradients in blocks), never stretched over a voxel (`far`) and never the flat mean (`FLAT_SCALE`). Far away the mips average the tile.
  Same code for voxel quads and column (`colq`) quads (both go through the same sampling block). Level 0 is unchanged.
- **Still far water** (user answer "tiled at every distance but still"): each animated world tile gets a *still copy* (an extra tile = its first frame, never rewritten;
  its layer + 1 sits in the original's flag bits 8..). Fragments of voxel size >= 8 blocks (level >= 3 = the column levels, `FLAT_SCALE`) sample the copy; levels 0-2
  keep the animated layer (user: "near LOD may keep the animation"). Costs one extra layer per animated water sprite (water_still, water_flow).
- **Ice in the mips (rule 2)**: new `ClassTable` ice bit (`set_ice`, from `Material::Ice` in `lod_vox.rs`); water and ice together count as the group's "surface" for rule 2.
  No format change (the data stays the same, only the mip choice changes), so no COMPAT bump; stored coarse sections of old worlds keep the old mips until they are re-meshed
  from fresh data (the mip pyramid is rebuilt when a section changes).
- **Skirts**: the voxel mesher's skirts exist only between two opaque voxels, so their top is the owner's voxel top, i.e. never above a liquid that stands on the neighbour's
  floor; the column mesher's skirts use the segments' solid overlap (under water). Pinned by a mesh unit test (water and ice neighbour); no code change was needed there.
  The brown line across the frozen lake of arm c (0.7.22) did NOT reproduce on main after F3 (arm c camera, tick 380-410, before and after: no line; level colours `MC_LOD_DEBUG=4`
  show the lake as level 2 beside real chunks), so the cause is argued, not seen: with ice in the top layer the opaque floor won the level-2 group (unit test
  `ice_keeps_its_surface_like_water` fails without the fix), putting a floor-coloured voxel top and wall above the ice at 4-block rounding. Open: re-check on a cold cache.
- `lodhold_rig.py` now writes `clouds:false` into options.txt (the old pictures had no clouds; the `clouds=off` key of rust-graphics.txt did not switch them off).
