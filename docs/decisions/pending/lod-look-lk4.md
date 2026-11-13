# LOD-LOOK LK-4 biome tint clipmap: decisions (agent a7cb6d78, 2026-11-12)

- **Clipmap in a storage buffer, not a texture array.** `render-vk` binding 8 is a host-visible `HostBuffer` (16 header words with the six window origins,
  then 18 layers of 256 x 256 `0xFFRRGGBB`); the CPU writes rows in place (rows first, origins after), the shader does its own bilinear for levels >= 1
  (four loads). Same maths as `textureSampleLevel` with REPEAT, no image / layout / staging code, no `set_tint_rows` per layer. The write is not
  synchronised with frames in flight: the worst case is one frame of the exposed strip of a window with a neighbour's colour.
- **Surface map = the biome of each column whose top is in the section** (`mc_lod::mesh::Surface { biome, mask }`, no `top` / `plant` bytes: the biome is a
  per-column value in 1.6.4, so the highest block of the column carries the same one as any other). The client keeps them per (level, section x, z), highest
  section wins. Travels in `SectionMesh.surface`; `VkTarget::upload` sets it, `remove` clears it (an empty mesh removes it too).
- **No dilation pass.** A column nothing knows shows its coarser level's texel, then plains. Unknown columns have no LOD geometry anyway.
- **Rows are computed on the game thread** with a work budget per tick (600k samples, about a millisecond; a `biome_blend` change at radius 7 spreads over
  ~25 ticks), not on a worker: the data is small and a worker would need the same locks.
- **Real chunks feed level 0** every 10 ticks and when the window moves (`DrawArgs.chunk_biomes`); they win over level 0 surface maps. Level 0's window is
  +-128 blocks (spec), so the real/LOD seam beyond that reads level 1 (2-block texels, bilinear).
- **No format / COMPAT bump.** Cache sections are voxels (they keep their biome byte); the quad's biome byte is simply 0 now and the shader ignores it for
  kinds 1..3. Spruce / birch (fixed tints) still read `tints[kind]`.
- **Numbers (rig view 32, ring 4, 1080p, `lk4-before` = LK-3 exe, `lk4-after2` / `lk4-after` = this):** terrain / foliage dE S 64-128 7.59 / 6.49 -> 7.52 / 6.38, S 128-256 12.36 / 15.82
  -> 12.35 / 15.77, E 7.56 / 6.29 -> 7.55 / 6.22 (every band equal or lower, nothing past its floor). Quads per resident section ~1620 -> ~1619 on this bench
  world (few biome edges inside the drawn sections; the two-biome unit tests drop 4 -> 1 top quads). #gp_lod 4k proxy 0.47 -> 0.47 ms (clean rounds).
- **`mc_net::lod_channel::VERSION` 2 -> 3**: LK-3 raised the codec FORMAT to 3 without it; the const assert in `mc-server` `lod_service_tests` did not compile.
- The unused `tints` entries for kinds 1..3 stay in the table (harmless; `LodTables.tints` also feeds the clipmap's colours).
