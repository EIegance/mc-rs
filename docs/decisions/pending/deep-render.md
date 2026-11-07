# deep-render: DEEP-FAR-RENDER, DEEP-FOG-EDGE, DEEP-HOLE-VIEW (user, first Deep expedition on 0.6.33, 2026-11-06)

No new registry row: all three act only in a world whose rows reach below 0 (the tall / Deep world, `worldgen-height`), nothing in vanilla bounds
changes. `MC_DEEP_VIEW=0` (client env, a test hook for before / after pictures) gives the original look of the two client-side parts back.

## DEEP-FAR-RENDER - cause (by reading the code; not reproduced with a picture)
* The protocol v2 send window (`mc-server/src/proto2_net.rs`, `wanted`) gave a player the Deep sections of the columns within 6 chunks only (7 kept),
  whatever the view distance: from y -60 at render distance 12-16 the Deep ended in a cut-away edge ~100 blocks out while the core band went on to
  the view's edge, so distant "chunks" in the Deep showed holes / the underside of the core band / the sky colour behind.
* Second cause of "sometimes": the pass spent its 8 columns per tick in x-then-z scan order (west edge first), so after a fall, a teleport or a
  fast descent the Deep under the player came last.
* Fix: a player below y -16 (kept to y 16, a hysteresis) has the Deep over the whole view distance (`wanted_in`; the vertical rule is unchanged: 64
  blocks in, 80 kept); the pass visits columns nearest first (`columns_nearest_first`). Cost: a Deep player gets up to ~960 columns of Deep
  sections at view distance 15 once (the sections are mostly stone, they compress well); a surface player gets nothing more (his y is over 16).
* Ruled out in the client (read, no change): section indices / render window use signed `min_sy` everywhere (`slot`, `notify_bands`, tests with -8..32);
  `notify_bands` marks the band sections and the core ones next to them; fog culling (`exact`) leaves nothing out while a sky is drawn; band sky fade.
* Not ruled out: an LOD ring below 0 (LOD is off by default, not read), the section graph over the Deep (`MC_GFX_DIFF=section_graph` on a Deep world
  would settle it). Ask the user for a screenshot of the next "wrong" distant chunk if it comes back.

## DEEP-FOG-EDGE
* Cause: `setupFog` clamps the render-distance fog to `100 * v^2` blocks under `v = light/16 + (y - bottom + 4)/32 < 1`; with a far distance over
  100 blocks (render distance 7+) that is a step from `far` to 100 at y -100 (bottom -128, light 0).
* Fix (`depth_fog::void_far_eased`, `Game::eased_void_far`): above the line the clamp continues as a smoothstep from 100 up to `far` over 12 blocks,
  and the distance moves towards its target over 1.5 s of real time (snaps after a pause). Below the line it is vanilla's value. The fog colour's
  darkening (no step) and the void particles are untouched.
* Picked: 12 blocks / 1.5 s ("a few blocks, about 1-2 s").

## DEEP-HOLE-VIEW - options
1. **Chosen: a dark disc at y 0 in the sky pass** (`sky_render::deep_void_floor`): near-black, opaque out to 45 % of the fog's reach and fading to nothing at it,
   drawn after the horizon plane, only while the eye is above y 0.5, only where nothing else is drawn (the sky pass is behind the terrain). Cost: one
   32-segment fan + ring. Looks like a dark pit; the fade means no dark ring at the view's edge.
2. Send the Deep to a player high above: the sections down a hole need the whole column below it (8 sections), for every hole in view: too much traffic for a rare view.
3. Render the few sections visible through the hole: needs the server to know which columns have holes and a client mesher path for sections it has
   no light for; costs the most, looks the best.
* Known limit: the disc is flat at y 0, so a Deep cave seen through a hole is not drawn (it was never: the sections are not there); a hole seen
  from below (eye under y 0) is unchanged.

## Found on the way: client panic with a hole through the core band
* A column open from the sky down into the Deep (a hole dug through the surface and the bedrock layer) has a height under 0. A block placed in its core
  band ran `World::update_height_map`'s sky light loop from that negative height and indexed the 16 core sections with it (`index out of bounds ...
  18446744073709551614`, thread main, in two of ~12 screenshot runs). Fixed (`for yy in old.max(0)..h`), test in `net_client/chunks.rs`. The user will
  have hit it digging holes.

## Evidence
* Hole view, 110 blocks up, looking straight down a 9 x 9 shaft: `docs/extensions/worldgen/img/deep_hole_before.png` (`MC_DEEP_VIEW=0`: the blue sky plane) and
  `deep_hole_after.png` (the dark floor).
* Fog edge, void fog distance for a 192-block render distance, light 0, bottom -128 (eye y: before / after): -88: 192 / 192; -92: 192 / 168; -96: 192 / 124;
  -99.9: 192 / 100; -100.1: 100 / 100 (the 92-block step is gone). `deep_fog_999_before|after.png` (eye -99.9 down a 200-block tunnel) are too dark to
  show the difference, the tunnel hides it; look at it in an open cavern. The time ease (1.5 s) is in the unit test only.
* The bench path (`MC_BENCH_SPEC`, now with `yaw` / `pitch` keys) pins the client's body; the integrated server may move the player back (fall damage,
  "moved wrongly") when the target is in unloaded or solid space: pictures in the Deep need the world spawn over them (`deep_view_scene.rs`).
