# PT22-BUGS: chickens flapping (B1, fixed), glass under water (B2, not a defect of the defaults)

## B1 chickens flap all the time - cause and fix
- Cause: `entity_net_smooth` (MOB-WALL-SNAP; the registry default makes it on in single player and on servers that enable it). Its client guard
  `World::net_smooth_guard` dropped the vertical velocity of a mob whose box touched a floor. `Entity.move` runs BEFORE the gravity, so the velocity a
  tick starts with is the pull of the tick before; with it zeroed the move never presses the box into the floor, `onGround` stays false, and
  `EntityChicken.onLivingUpdate` flaps the wings (`flap_speed` 1) - every standing or walking chicken, as soon as the flag was on for the world
  (found with a real integrated server + client over the memory pipe: grounded until the first position packet, airborne after).
- Fix (`mc-core/src/world/net_smooth.rs`): a floor the box only RESTS on (depth 0) leaves the velocity alone; a box a hair inside a floor (up to 0.05, the
  1/32 rounding) is lifted onto it (by the overlap + 1e-9) and keeps its velocity, so the move stops it there and sets `onGround`. Deeper overlaps, ceilings
  and walls behave as before. Flag off: untouched (vanilla).
- Tests: `net_smooth::tests::a_standing_mob_is_on_the_ground_with_the_flag_on_and_off` (chicken, zombie, resting and a hair inside), the single-player
  one `net_client/sp_chicken_tests.rs` (integrated server, 8 chickens on a floor, flag on and off), the server probe `world/chicken_ground_tests.rs`
  (server y is exact on a floor) and the two client entity tests (walking chicken, 60-tick refresh).
- Side effects of the fix: other remote mobs on the client (sheep eating grass, wolf shaking, slime landing, any `onGround` read) were affected the same way and are now vanilla again.
- Decision: horizontal contact with a wall still drops the velocity into it (the guard's purpose); that clears `collidedHorizontally` on the client only.

## B2 glass under water
- Rig: worlds `ptwg` / `ptwg2` (tools/screens/build_world.py: glass, stained glass, panes, stone bricks under 1-6 blocks of water), scenes `pt22_gw_*`,
  `tools/scripts/pt22_glass_water_shots.py`; shots in `U:/mcwt/reports/pt22-bugs/before/` and `before2/`.
- With the defaults (translucent_sort on, clear_glass_water on) the water surface lies over glass, panes and stained glass at every depth and angle
  tried (above, low angles, dusk): no spot without the water tint. With `translucent_sort` OFF (1.6.4's order: nearest translucent surface only, depth
  prepass) the water texture is missing over glass, panes and stained glass, with sharp dark squares round them (`p_low25_sortoff.png`,
  `k_far_down_sortoff.png`): that is the described symptom, so the user's build probably has translucent_sort off (or an older build). Not a code defect
  of the option on; no change made. Check the user's `translucent_sort` setting. Night and LOD variants were not distinguishable here (the scene's night
  time did not change the picture; LOD only matters beyond the render distance).
