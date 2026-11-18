# lod-ramp (LOD seamless slice 4)

- No new setting: the ramp exists only while the distant terrain is drawn (the terrain gets a seam rect from the LOD cover mask in `set_cover`; no LOD / empty mask = zeros = the shader's output unchanged). The LOD extension's own switch is the switch.
- Ramp: the last 16 blocks of the bounding box of the real columns; the weight is linear (1 at the edge, 0 at 16 in), computed per vertex and interpolated; the vertex light (block, sky) mixes toward the flat provoking-vertex light (`@interpolate(flat)` copy, taken after dynamic lights). All terrain passes (solid, cut-out, water).
- Shared formula: `parts/seam.wgsl` `water_rgba` (texel * tint * shade * lightmap, alpha texel * k * lm.a) used by `terrain.wgsl` fs_main / fs_ms (tint = vertex colour, shade 1: bit-identical to the old product) and `lod.wgsl` water pass (tint clipmap, face shade, misc.z = 1.0). Fog already shared (`parts/lod_fog.wgsl`); not changed. LOD water now multiplies (texel*tint*shade)*lm instead of (texel*tint)*lm*shade: float order only.
- The bounding box means a hole at the edge of the real terrain (a column not yet meshed) ramps by the box, not by the hole; the ramp is a light softening only.
- Not done (later per plan): the mip rule for water groups (slice 3), T3 bricks (drops the ramp).
