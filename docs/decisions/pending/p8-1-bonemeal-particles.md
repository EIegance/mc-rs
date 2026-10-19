## D-pending: P8-1 bone meal sparkles (not reproduced on HEAD)

What: the playtest report "bone meal makes no green sparkles" (user, 2026-10-19, last night's Rust build) was checked end to end
with a live scripted client (tools/scripts/check_p8_1_bonemeal.py) and a unit test
(crates/client/src/particles/event_tests.rs `bone_meal_makes_fifteen_happy_villagers_over_the_block`). On HEAD no defect was found,
so no fix is made. The test and the harness stay as the regression evidence.

Path checked, each step by evidence:
- Server: `DyeItem.useOn` bone meal -> `fertilize` -> `do_event(2005)` -> packet 61 to every player within 64 (oracle_tooluse
  `bonemeal` already matches the original's connections, both players).
- Client routing: packet 61 -> `Event::Aux` -> `ParticleManager::world_event` 2005 -> `bone_meal`. Live: the particle histogram goes
  0 -> 15 `HappyVillager` (depth-suspended, sprite row 2 column 5) for grass, sapling, wheat and carrot, on mc_serve and on the
  integrated server, survival and creative (all 16 uses; `block == 0` gives none, as vanilla).
- Drawing: the sapling and carrot screenshots show the green sparkles (particles.png cell 82 is opaque green). Grass sparkles spawn
  inside the solid grass cube (y + nextFloat * 1.0) and are mostly occluded, as in vanilla.
- Particle frustum culling (VK1, on by default): the sparkles are drawn with it on. The culling box is computed from the same corners
  the quad is drawn with; the frustum is the GL matrix (`MC_FRUSTUM_CHECK`: worst difference 3.6e-7).

Open (not a cause found):
- The camera vectors of the particle pass use the raw yaw and pitch (`render_particles`), the GL camera uses the interpolated
  ones (`transformCamera`). Vanilla does the same (`Camera.update` reads `camera.yaw`/`pitch` raw), so this is not a deviation;
  the culling box follows the drawn corners, so it does not hide a drawn quad either.
- Vanilla's `particles` option: minimal (2) draws no particle of these kinds at all, decreased (1) keeps two thirds. A report of
  "none" on minimal is vanilla behaviour; the user's option value is not known here.
- Not tested: a playtest with the Vulkan renderer (not in this build) and a long-running world with a full depth-suspend layer
  (the 4000 cap is shared with the ambient `depthsuspend` flood; the sparkles still live through their 25-100 ticks in it).

Harness notes: the client's `particles` histogram names a DepthSuspend with the villager's cell `HappyVillager`; the ambient flood
sits at the 4000 cap in open air, so a plain DepthSuspend count cannot show the event.
