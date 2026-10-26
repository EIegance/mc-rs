# SOD-22b: the late sky also with the clouds drawn before the terrain (`vk_sky_after_opaque`, no new row)

Facts (code: `sky_render.rs`, `game.rs` frame order; the original draws sky, clouds (camera below y 128), terrain):
- The sky writes no depth (`DepthMask(false)` all through `renderSky`). The depth buffer is cleared to exactly 0 (reverse-Z).
- The clouds blend (`SRC_ALPHA, ONE_MINUS_SRC_ALPHA`) over the sky and **write depth for every fragment of the layer, transparent texels too** (no alpha test).
  Fancy: pass 0 colour mask off, pass 1 colour, both `LEQUAL`, same vertices (pass 1 passes on the nearest face only). Fast: one plane, colour and depth.
- The opaque terrain tests `LEQUAL` against the clouds' depth `c(p)` and overwrites the colour (no blend) where it passes.

Proof. Per pixel p, `c` = the layer's nearest depth (0 where there is none, larger = nearer), `T` = the terrain fragments in draw order.
Original: stored depth starts at `c`; a terrain fragment passes iff `d >= min-so-far`; the colour is the last passing fragment's, else `cloud(sky)` if
`c > 0`, else `sky`. New order: (1) the layer's depth (same draw, colour mask off): stored = `c`, colour untouched. (2) the sky with viewport depth range
[0,0] (fragment depth 0), `GL_NOTEQUAL`: it passes iff stored != 0 iff `c > 0` (nothing else has written depth yet); the sky writes no depth, so every
one of its draws sees the same set; each pixel gets the same sequence of blends as in the original. (3) the layer's colour pass: `LEQUAL` against its own
depth passes where the original's pass did (fast: the same plane fragment; fancy: pass 1 as in the original), blended over (2) = `cloud(sky)`.
Colour at p = original's after the clouds. (4) The terrain tests against the same stored depth as in the original: identical passes, identical colours,
ties included. (5) The sky again, `GL_EQUAL` against 0: it passes iff nothing wrote depth: `c = 0` and no terrain, i.e. exactly the pixels the original
left as pure sky; (2) and (5) are disjoint and the sky draws on them are the original's. The depth buffer after (4) is the original's, so everything
after the terrain (water, entities, weather) is unchanged. Terrain fragments that failed against the layer wrote nothing in either order.
Not exact without the depth prepass: a single depth buffer cannot tell "terrain nearer than the layer" from "terrain behind it" after the fact
(no stencil: the depth attachment is D32_SFLOAT), which is why the layer's depth goes first and the sky is split in two by it.

Cost: the layer's colour pass is a second draw (fast clouds: the plane drawn twice, the first with the colour mask off; native uncached fancy clouds
rebuild their 64-cell batch once per phase, the cached mesh does not); the sky's geometry is submitted twice (its fill is not: the two draws reach
disjoint pixels). Saved: the sky's fill under the terrain outside the layer's projection. Looking up at the layer saves little.

Decisions: (1) no new row; the hint no longer mentions clouds. (2) The ColorMask restore after the depth phase is an extra call only in this mode.
(3) The vanilla path (`vk_sky_after_opaque` off, emulated terrain, GL renderer, End/Nether, camera above y 128) calls `render_clouds(.., Both)` = the
old code. (4) `tools/scripts/sky_late_diff.py`: the `clouds`/`clouds_fast` variants now expect the late sky; added `c_sunset`, `c_night`, `c_rain`
(fancy and fast). Test: `render-vk/tests/emu.rs` `the_sky_with_a_cloud_layer_drawn_before_the_terrain_is_the_original_order`.
