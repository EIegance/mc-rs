# LOD-G6 face culling (quad culling by face direction)

- Solid LOD quads are stored sorted by face; the section table holds the start of faces 1..5. `cs_cull` (and the CPU path) draws only the faces that can
  face the camera (`face_mask`: +axis face iff camera beyond the min plane, -axis face iff before the max plane; inside the slab both) as up to 3 runs.
  Water stays one two-sided range. Lossless: pictures identical on/off (tests, lod_shots).
- Switch: no registry row (lossless, no user-visible effect); `MC_LOD_NO_FACECULL=1` turns it off for A/B, `LodRenderer::set_face_culling` for tests.
  Default on. Say if a settings row is wanted.
- Measured (lod_shots, 48-chunk generated world, 960x540): vertices drawn 55 % of all-faces at 32 and 80 chunk distance, 0 differing picture bytes.
