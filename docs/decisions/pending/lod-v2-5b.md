# LOD V2-5b: plane sections merge lit faces without the baked light (branch lod-v2-5b, WIP)

Follow-up of lod-v2-5.md ("merge-key relaxation"). STATE: code + unit test done, measured once (noisy), screenshot gate and preland NOT run (PC restart interrupted).

- **Mesher** (`mc-lod/src/mesh.rs`): new `mesh_section_cut_plane` (`mesh_impl(.., plane_merge)`). A merge cell gets bit 39 `PLANE_LIT` when the face is a solid (not water) face of level <= `SMOOTH_LIGHT_MAX_LEVEL`
  whose front cell is a non-opaque light (the plane has that cell, so the shader lights the face from the plane); `merge_key` masks the light byte (bits 16..24) for such cells. Cut / step / morph walls, skirts, cards,
  faces with an opaque or absent front, morph builds and levels >= 2 keep light in the key. The quad keeps the first cell's baked light (the fallback value).
- **Client** (`lod_render.rs`): the cut branch calls `mesh_section_cut_plane`; A/B switch `MC_CP3_OFF=planemerge` (also off with `lightplane`).
- **Test**: `a_plane_section_merges_its_lit_faces_without_the_baked_light_and_covers_the_same_faces` (fewer quads, same faces / states, a face only changes baked light when the plane has its front cell). mc-lod: 204 passed.
- **Known look deviation (needs the user's nod or a fix)**: with the Smooth Lighting option OFF (or a section whose plane could not be uploaded: side-range pressure) the shader uses the quad's baked light, which is now the
  first cell's light for the whole merged quad instead of per-cell. With smooth on (default) the picture is the plane's, identical by construction.

## Numbers so far (same exe, `lodgpu_survey.py` via pc_gate --bench, 1920x1080, LOW POWER both arms, forest + plains, 2 rounds, warm 1800; A = on, B = `MC_CP3_OFF=planemerge`)
Resident LOD quads (all levels; levels >= 2 are unchanged, so the near-level cut is bigger), A vs B:
forest rd16 8.22M / 9.21M (-10.7 %), rd24 9.42 / 10.22 (-7.8 %), rd32 8.23 / 9.56 (-13.9 %); plains rd16 8.03 / 9.00 (-10.8 %), rd24 9.46 / 10.19 (-7.2 %), rd32 8.91 / 9.98 (-10.7 %);
rd12 not comparable (fill still running: forest 14.60 / 14.35, plains 14.86 / 15.77).
Drawn quads: forest rd12 0.98 / 0.80M, rd16 0.52 / 0.61M, rd32 0.25 / 0.20M (view-dependent, LOD still settling: not a clean signal).
LOD pass GPU ms (median of 2 rounds) is NOISE-DOMINATED (rounds differ 0.6 vs 1.9 ms for the same side): e.g. forest rd16 0.701 / 0.707, rd24 0.480 / 0.480, plains rd24 0.499 / 0.516; frame GPU ms within noise.
=> no measurable GPU win yet; quad count win about 7-14 % of all resident quads. A 3-round warm 3000 run was started and cancelled.
- Left: clean GPU A/B (longer warm, 3+ rounds), seam screenshot A/B (`lodgpu_gate.py --off planemerge`, same exe), decide the smooth-off deviation, `preland.py --quick --vm ovh`.
- Exe for A/B: D:/mc-offload/scratch/agent-a68e0c13615401c54/cross/mc-client.exe (release, commit de4a855a); worlds + LOD caches in `.../gs`.
