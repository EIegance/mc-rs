# LOD V2-5b: plane sections merge lit faces without the baked light (branch lod-v2-5b, WIP)

Follow-up of lod-v2-5.md ("merge-key relaxation"). STATE: code + unit test done, measured once (noisy), screenshot gate and preland NOT run (PC restart interrupted).

- **Mesher** (`mc-lod/src/mesh.rs`): new `mesh_section_cut_plane` (`mesh_impl(.., plane_merge)`). A merge cell gets bit 39 `PLANE_LIT` when the face is a solid (not water) face of level <= `SMOOTH_LIGHT_MAX_LEVEL`
  whose front cell is a non-opaque light (the plane has that cell, so the shader lights the face from the plane); `merge_key` masks the light byte (bits 16..24) for such cells. Cut / step / morph walls, skirts, cards,
  faces with an opaque or absent front, morph builds and levels >= 2 keep light in the key. The quad keeps the first cell's baked light (the fallback value).
- **Client** (`lod_render.rs`): the cut branch calls `mesh_section_cut_plane`; A/B switch `MC_CP3_OFF=planemerge` (also off with `lightplane`).
- **Test**: `a_plane_section_merges_its_lit_faces_without_the_baked_light_and_covers_the_same_faces` (fewer quads, same faces / states, a face only changes baked light when the plane has its front cell). mc-lod: 204 passed.
- **Smooth Lighting off (resolved)**: the mesh jobs read the option (`lod_render::PLANE_MERGE`, set by `LodDraw::tick`); with it off the old merge key is used (no look change), and a change of the option meshes the resident levels 0-1 again
  (`LodView::remesh_near`; the mesh version carries the flag, so the new mesh is a real upload). A section whose plane did not fit the side range (budget pressure) still shows the first cell's baked light on merged quads (rare, best effort).
- **Picture gate** (`lodgpu_gate.py --off planemerge`, RD16, same exe, smooth on): forest A/A2 6602 px, A/B 6555 px; plains A/A2 7767, A/B 8058 of 2.07M (noise floor, max channel 220-237 both); looked at A and B: identical.
  Shots: D:/mc-offload/scratch/agent-a68e0c13615401c54/gs/gate/{forest,plains}-16-1920x1080-{A,A2,B}.png

## Numbers (same exe, `lodgpu_survey.py` via pc_gate --bench, 1920x1080, LOW POWER both arms, warm 2400 / 600 frames, 3 interleaved rounds, medians; round spread < 1 %; PC otherwise idle)
A = merged by plane, B = `MC_CP3_OFF=planemerge`. resident quads (all levels), LOD pass ms, frame GPU ms:
| scene rd | quads A / B | LOD ms A / B | frame ms A / B |
| forest 12 | 19.31M / 21.25M (-9.1 %) | 1.389 / 1.518 (-8.5 %) | 1.698 / 1.830 (-7.2 %) |
| forest 16 | 8.22 / 9.21 (-10.7 %) | 0.644 / 0.712 (-9.6 %) | 1.000 / 1.064 (-6.0 %) |
| forest 24 | 11.86 / 13.35 (-11.2 %) | 0.786 / 0.875 (-10.2 %) | 1.254 / 1.348 (-7.0 %) |
| forest 32 | 13.69 / 15.33 (-10.7 %) | 0.774 / 0.868 (-10.8 %) | 1.396 / 1.491 (-6.4 %) |
| plains 12 | 18.96 / 20.74 (-8.6 %) | 1.386 / 1.533 (-9.6 %) | 1.664 / 1.811 (-8.1 %) |
| plains 16 | 8.03 / 9.00 (-10.8 %) | 0.529 / 0.594 (-10.9 %) | 0.879 / 0.947 (-7.2 %) |
| plains 24 | 11.22 / 12.54 (-10.5 %) | 0.731 / 0.827 (-11.6 %) | 1.284 / 1.380 (-7.0 %) |
| plains 32 | 13.17 / 14.64 (-10.0 %) | 0.835 / 0.947 (-11.8 %) | 1.548 / 1.663 (-6.9 %) |
Raw: D:/mc-offload/scratch/agent-a68e0c13615401c54/survey4.log. Exe: .../cross2/mc-client.exe.
