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
- **Cost.** Quads: a lone post none; a straight line of 3+ posts +8 quads (14 against 6: the ends and the middle differ in state, so a side / top / bottom face is 3 quads); a pen of four lines +32; a village / forest has next to
  no fence lines (the village's lamp posts and well are lone posts), so the resident count does not move (RD12-32 gate runs: resident quads within the run-to-run spread of the LOD fill, 3.3 M vs 3.3 M at RD24). Tiles: about 60 more of 4096.
  GPU ms (RTX 4060 Ti, 1080p, 2 interleaved rounds, medians, before = origin/main f9adbae13, after = this branch; the bench world with a fence platform): LOD pass RD12 0.79 -> 0.76, RD16 0.64 -> 0.64, RD24 0.17 -> 0.18,
  RD32 0.17 -> 0.17; whole GPU frame 1.15 -> 1.09, 1.07 -> 1.10, 0.67 -> 0.72, 0.70 -> 0.75 (noise; the camera there is at the village, the platform is real chunks). CPU main ms the same within 0.1.
- **Shots** (before / after / real-chunk truth): `U:/mcwt/reports/lod-shapes-2-shots/R1..R3-rails-before|rails-after`, `R*-truth`, `C1 C2` (rig: `tools/scripts/lodrails_build.py` builds a fence platform at y 99..100 with /fill, then
  `lodpt18b_shots.py`). The after pictures show the pen, the L, the long line and the wall / nether fence lines with their rails like the truth; before they are a row of posts.
