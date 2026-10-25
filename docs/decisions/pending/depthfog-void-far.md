## D-pending: EXT-DEPTHFOG also scales the void fog's distance

What: the `depth_fog` slider (0-100, 100 = vanilla) now scales BOTH void effects of vanilla `GameRenderer.setupFog`, not only the fog-colour
darkening (`setupClearColor`) that it already scaled. Near the bottom of the world vanilla pulls the render-distance fog in: with
`var11 = light / 16 + (y + 4) / 32` under 1, `var9 = max(5, 100 * var11^2)` and the far distance becomes `min(renderDistance, var9)`.
The port's `setup_fog` now calls `depth_fog::fog_far(normal, clamped, percent)`: 100 gives vanilla's clamped value bit for bit, 0 gives the
normal render-distance far distance, and in between the far distance moves the same share of the way from normal to clamped. The start
(a quarter of the far distance, or 0 for the sky) and the end follow it, since both are proportional to the far distance.

Why: the user reported that the slider only lessened the darkening and left the near, thick void fog in place. Both effects come from the
same vanilla block, so both are scaled by the same share, as the colour term was.

Alternatives: scale the start and end separately (rejected: vanilla's start and end are both fractions of one far distance, so one
interpolated value keeps that relation); apply the share to the light term instead (rejected: it is not a distance, and the clamp is what
moves the fog).

Scope: the render-distance fog and the sky's fog (mode -1), which share the far distance in vanilla, follow the slider. Blindness and
liquids keep their own distances. The thick fog (`isFogThick`, Nether and End) is derived from the same far distance in vanilla, so it
follows as well. `fog_scale` (VK-D) and `fog_mode` (VK-FOG) are applied after this, as before.

Evidence: unit test `depth_fog::tests::the_void_fog_distance_is_normal_at_zero_interpolated_between_and_vanillas_at_100` (normal 128,
clamped 40: 0 gives 128, 50 gives 84, 100 gives 40 with the same bits; monotone in between) and the existing colour tests, all 4 `depth_fog`
tests pass on the VM (`remote.py test --vm aws -- --profile release -k depth_fog`). Rust-only scenes: `xui_depthfog0` and `xui_depthfog100`
(y -5, the far distance is pulled in at 100 and not at 0) and the new `xui_depthfog0_y5` (y 5, depth_fog 0: the normal far distance).
