# LOD V2-5: per-vertex smooth light for the near LOD (branch lod-v2-5)

Spec: V2-PLAN D4 / row V2-5 (shading bricks), BEST-LOD-TECH T3, LOD-TECH-HARDENED T3. What is built is the near-level slice of it; the rest stays unbuilt (see Open).

- **Light plane** (`mc-lod/src/mesh.rs` `light_plane`, `SectionMesh::light`): per section of level 0 and 1 with solid quads (the levels that bake `smooth_light`), the light (sky << 4 | block) of the 34^3 cube
  (section + 1-voxel apron), one byte a cell; 0xFF = no light (opaque cell, diagonal / absent neighbour section). Real 0xFF (sky 15 + block 15) is stored 0xFE.
  No codec / cache / `COMPAT` change: the mesh is derived at runtime, nothing of it is stored.
- **Side data** (`render-vk/src/lod/mod.rs`): rides in the LK-5 side range: flags bit 1, plane after the occupancy (`SIDE_LIGHT_SECTION_WORDS` = 11 057 words = 44 KB a section). `SIDE_WORDS` 16 Mi -> 24 Mi
  (64 -> 96 MiB). Best effort: when the full range is not free the section takes the occupancy alone (quad light), then the old evict / wait path. `upload_with_side` is the new entry (`upload_with_occupancy` = no plane).
- **Shader** (`lod.wgsl` `smooth_light_field`, `lm_smooth`): vanilla's corner rule on the plane's four cells in front of the face (blocked / unknown -> front cell, diagonal -> front when both sides blocked),
  corners interpolated with the AO's ramp, lightmap read at the fractional (sky, block) like vanilla's linear lightmap. Only the solid pass, only quads with a plane (not cards, skirts, cut / step / morph walls),
  gated by `frame.ao.x` (the Smooth Lighting option, live): off = the quad's baked light as before. mc-lod `plane_face_light` is the CPU mirror (test: middle = baked `smooth_light`, corners = vanilla's, bilinear).
- **Decision (spec deviation)**: no 3D-texture brick pool, no half bricks, no coarse mips: the near levels are the only ones that shade by light (levels >= 2 carry a mean light and no smoothing), the side buffer
  already is the per-section store with eviction, and manual 4-cell sampling matches vanilla's corner rule exactly where a filtered 3D texture only approximates it (and needs the dilation hack for opaque cells).
- Mesher unchanged (quads still merge by the baked middle light, so the quad count is the same); with the plane present that key is a pure cost: dropping light from the merge key for plane sections is a follow-up.
- A/B switch: `MC_CP3_OFF=lightplane` (no plane built; same exe on both sides of a bench).
- **Open**: coarse-level AO/light bricks (V2-5's levels >= 2 part), merge-key relaxation, half-resolution planes for a smaller budget, light plane for water.
