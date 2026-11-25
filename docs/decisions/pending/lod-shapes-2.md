# LOD-SHAPES-2 (branch lod-shapes-2): fence / wall rails in the near LOD (QUEUE LOD-V2-5-REST)

- **State of the row.** Slabs and stairs were already lowered at level 0 by LOD-SHAPES (`lod-shapes.md`, landed); the open parts were fence / wall rails (the 2-step stair top and upper
  slabs as lifted bottoms are still not done). This slice = rails.
- **How (no quad / store / cache format change, no COMPAT bump, no shader change).** `ClassTable` cells are u16 now: bit 7 `THIN` (render types 11 / 32: fences 85, 113, wall 139), bit 8 `LINK`
  (what a fence connects to besides its own id, vanilla `canConnectFenceTo`: a full opaque cube that is not a pumpkin, a fence gate). The mesher (`mesh.rs rail_bits`) rewrites the
  **meta nibble of a thin voxel's quad state** to its connections (1 west, 2 east, 4 north, 8 south; levels 0 and 1, 0 above; an absent neighbour section does not connect).
  `client/lod_tables.rs` fills the tile table for every such state: `thin_frame` = the post plus the rails toward the connected sides as cut-out texels of the same tile mechanism the
  posts already used (fence: two rails 2/16 wide at rows 1..4 and 7..10; wall: a 6/16 section 13/16 high; top / bottom: strips between the post and the edge). A side face only
  sees the two bits along its own axis (a rail toward / away from the viewer is inside / behind the post), so a face has <= 4 tiles and a top <= 16 per block id (3 ids): about 60
  tiles in all, equal masks share a tile.
- **Look.** A fence line is one merged quad per run of equal connections. The faces between two linked posts stay hidden (same id), as before.
- **Decision: the wall's mossy type is not told apart** (the meta nibble holds the connections; a wall's tile uses the plain cobblestone sprite). Mossy walls are placed by players
  only (no 1.6.4 structure).
- **Decision: levels 0 and 1.** At level 1 a voxel is 2 blocks, the post is already fat (4/16 of two blocks); the rails keep that proportion. Level 2+ keeps the bare post.
- A fence against a snow layer / cactus / lava / slab / stair gets no rail (not links; vanilla: not a full cube).
