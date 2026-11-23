# LOD-SHADOW-LINES (playtest P19-10): straight dark lines across distant desert

**Root cause.** The LOD ambient occlusion (LK-5) reads a section's occupancy cube: the section's 32^3 voxels plus a one-voxel apron
from the six face neighbours (`mc-lod/src/mesh.rs` `occupancy`). An apron voxel on an edge of the cube (two coordinates outside)
lies in a diagonal section the mesher does not have; it copied the voxel of the FIRST outside axis in x, y, z order. For a top
face on the section's top layer (y = 31) at the x border, the cell beside the one in front of it is (32, 32, z): the x axis won,
so it copied the east neighbour's (0, 31, z) - the ground beside the border, one voxel BELOW the real cell (air). Every top
face along every x border of a section whose ground sits on its top layer got a solid side + diagonal: AO 0.6 over one block,
both sides of the border = a thin dark line along each 32-voxel border in x. Desert ground near y 62-63 is the top layer of
level-0 (32..63) and level-1 (0..63) sections, so flat sand showed long straight lines, seen from high up as a fan of
lines running away from the camera. Confirmed with `MC_LOD_DEBUG=5` (raw AO) top-down: lines only on x borders, 32 blocks apart.

**Fix.** An edge / corner apron voxel is opaque only when the nearest voxel of EVERY face neighbour it touches is opaque
(absent neighbour = open, as before). Flat ground: no line. Cost: a wall standing exactly on a section's top-layer border
corner may lose a little corner shade there (invisible next to the line). Step contours keep their normal vanilla-rule AO.
One file: `crates/mc-lod/src/mesh.rs` (no shader / renderer change; no cache format change: the occupancy is rebuilt with
each mesh). Tests: `flat_ground_on_the_top_layer_casts_no_occlusion_line_on_a_section_border`,
`an_edge_apron_voxel_is_opaque_only_where_every_face_neighbour_it_touches_is`, the seam test updated.

**Not changed.** The step-edge contour shading (one-block AO ramp at a voxel step, as vanilla's 1-block step) is as before.
Shots: `U:/mcwt/reports/shots/lod-shadow-lines/`.
