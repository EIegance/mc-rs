# CLOUDS-FAR: decisions (builder, 2026-10-26)

Spec: clouds past the render distance, a soft fade at their end, off by default (user 2026-10-25).

- Settings on Details (it holds 11 controls with them): `clouds_far` (off), `clouds_far_distance` (chunks, 8-64, default 32),
  `clouds_far_fade` (0-100 %, default 70; where the fade begins as a share of the distance; 100 = hard edge). All Live.
- The fade is the clouds' own alpha, per vertex, a smooth step from the fade start to the distance (measured on the ground from the camera).
  Quads inside the fade zone are cut into pieces (fancy cell caps 4 x 4, fast squares 2 x 2) so the edge is round, not a polygon of 96-block quads.
- Fog: with the option on the clouds keep the terrain fog's start but their fog END is the cloud distance (not the render distance), so near
  clouds look like vanilla's haze and far ones turn towards the fog colour while fading out. Under water, in lava and under Blindness the
  clouds are vanilla's (the fog hides them there anyway).
- Vulkan: the cached fancy mesh (`vk_cached_clouds`) is NOT used while the option is on. Its mesh is a fixed 8 x 8 grid with one colour per face
  group; a per-vertex alpha would need a new vertex stage and a bigger mesh. The far clouds are one tesselator batch per frame (both passes draw
  it), the same way for GL and Vulkan, so the two renderers draw the same picture. Measured (Vulkan, 4K, `clouds_far_bench.py`, 5 rounds):
  GPU +0.04 ms fancy, +0.01 ms fast; main thread +0.45 ms fancy, +0.32 ms fast. Off, the cached mesh is untouched.
- SOD-22b (clouds before the terrain, late sky): the far clouds follow its phases (depth pass, sky, colour pass). Pieces of the fade zone meet
  coarser quads with T-junctions, so with the option on `sky_late_diff.py` finds 1 differing pixel in 3 of 300 cameras for the fast clouds
  (fancy: identical); with it off all 18 variants are identical. Accepted: a pixel at a T-junction, not visible.
- The projection's far plane is raised to `distance * 1.05 + 64` blocks while the option is on (the vanilla far plane, twice the render
  distance, would cut the clouds off); this slightly lowers depth precision in the distance, only with the option on.
- The fancy grid keeps vanilla's asymmetry (cells -n+1 ..= n): it is sized so the short side reaches the distance; the long side's cells are
  dropped where they lie wholly past it.
- Dimensions other than the overworld draw no clouds, as before.
