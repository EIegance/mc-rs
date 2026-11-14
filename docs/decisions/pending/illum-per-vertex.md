# illum-per-vertex (user 2026-11-14: all dynamic lights back to per vertex; fix Illumination within it)

User: "per vertex was great for everything, we only changed it for Illumination's weird lighting. Let's not even use per pixel for that though - try to
just change Illumination to work better."

## What was removed
Per-pixel dynamic light (e6b14f41a, d84dddb62, 561074e18): `VertexOutL`, the `_l` vertex / fragment entry points and the lit pipeline key bit in
`terrain/renderer.rs`, `dyn_light` in the fragment shader. `terrain.wgsl` is per vertex again (`dyn_block_light` in `place`, the 0.7.8 cost path), keeping
two cheap things of the per-pixel work: the set-bit loop over the section's mask and the squared-distance early outs. Cost measured per-pixel on the user's
GPU: terrain 0.82 / 0.88 / 1.11 ms at 0 / 1 / 4 lights.

## The artefact (ILLUM-EDGES, user 2026-11-10)
The Illumination helmet's cone had an angular edge from 11 to 32 degrees off the axis. Within a few blocks of the wearer that is narrower than the 1 x 1
faces of the terrain (at 3 blocks: 1.3 blocks wide, a step of ~12 of the peak 15 levels across one face). Per vertex, a face interpolates its four corner
levels along ONE diagonal (two triangles), so any edge that is not smooth over a block shows the triangulation: "triangular edges in motion when looking
across nearby complex block depths" (the nearby walls / ledges are exactly where the cone edge is narrow).

## The fix (free: the same ALU class per vertex, no extra pass, no extra varyings)
`cone_level` is now a function that a vertex grid can show: lateral distance `q` across the axis over a width `a * tan32 + CONE_SOFT` (CONE_SOFT = 3 blocks:
the width never falls below 3 blocks, so no edge is narrower than ~2 blocks), full strength inside 25 % of the width (`CONE_CORE`), smoothstep to 0 at the
width, and an axial ramp-in over the first 1.5 blocks (`CONE_RAMP`) (no kink at the apex; 0 behind the light). Worst step between two neighbouring vertices on a plane
2 to 12 blocks out: 12.6 -> 5.5 levels (the unit test bounds it at 40 % of the peak at 3 / 4 / 5 / 8 / 12 blocks).
The section mask test (`cone_meets_box`) measures the angle from the apex moved back by `CONE_SOFT / CONE_TAN`: the lit region is that cone (the
brute-force mask test still proves every lit point is in its section's mask). The client's CPU mirror (`client/src/dyn_lights.rs cone_level`) has the same
constants (the `the_cpu_cone_is_the_shaders` test compares them).

## Decisions
- Look: the lit cone is a little wider and softer than before (edge ends at ~47 degrees 10 blocks out instead of 32; the same reach and peak). No new setting.
- The `max(block light, dynamic level)` kink and the point-light distance falloff are unchanged (point lights were never the artefact).
- Not done: a per-vertex scheme cannot show an edge narrower than a block at all; that is the price of the flat cost.
