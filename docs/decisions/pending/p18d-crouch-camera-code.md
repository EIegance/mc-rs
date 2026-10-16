## D-pending: P18d the crouch "camera animation" was the walk distance and the FOV, not the eye (two bugs fixed)

**What.** The user is certain the original animates the first-person camera when you crouch / stand up "like view bobbing". P18b / P18c proved
the eye height identical, so the rest of the camera code was read end to end (`GameRenderer.tick / tickFov / getFov / transformCamera / applyHurtCam /
applyViewBobbing / renderItemInHand`, `ItemInHandRenderer.renderHand / tick`, `InputClientPlayerEntity.tick / getAdjustedMovementSpeed`, `KeyboardInput`,
`Entity.move`, `PlayerEntity.mobTick`). Two port bugs found, both fixed, proved against the original's LIVE game while walking.

**Every value the sneak key changes (vanilla line -> port).**
1. `Entity.move` `var20 = onGround && isSneaking() && player` gates `walkDistance` / `distanceMoved` / step sound (`makesSteps() && !var20`, Entity.java:399, 590):
   a sneaking player on the ground adds NO walk distance (the bobbing phase `-(walkDistance + d * partial) * PI` freezes) and plays NO step sound.
   Port: `mobs.rs living_move_by` ignored it - **BUG, fixed** (`MoveResult.sneak_edge`). Also silences the server's step sounds of a sneaking player.
2. `GameRenderer.tick` runs `tickFov` BEFORE `world.tickEntities` (Minecraft.java:1372 / 1386): the FOV multiplier eases (x0.5/tick) towards the speed of the
   tick before. Sneaking cancels a sprint at once (`movementForward` x0.3 < 0.8, InputClientPlayerEntity:180), so the FOV falls 1.15 -> 1.0 over ~4 ticks
   (the visible "animation" when you crouch while sprinting). Port: `tick_fov` ran after the body's tick, one tick early - **BUG, fixed** (`Game::tick_world`;
   kept in the movement-speed path, no change to `adjusted_movement_speed`, so the speed-potion work (E1) is untouched).
3. `eyeHeightSneakOffset` (0.2 on press, x0.4 per `Entity.move`, `y = minY + eyeHeight - offset`): ported, curve proved by P18c. 4. `KeyboardInput` x0.3 on
   `movementSideways / Forward`: ported (`walk.rs`). 5. `bob` (`PlayerEntity.mobTick`: eased 0.4 to the horizontal speed, <= 0.1; sneaking holds ~0.0354) and
   `tilt`: ported, identical. 6. `applyViewBobbing`, `transformCamera` (`eyeHeight - 1.62` = 0), `applyHurtCam`: not sneak dependent / ported. 7. Hand
   (`renderHand`: eased pitch / yaw, equip height, swing): no sneak input. 8. Sneak edge clamp 0.05, sprint reset `doubleTapSprintTime = 0`: ported.
   9. Third person / other players (limbs, name tag at 32 blocks, body lean): P18b, ported.

**Result (original | port, per frame, `sim_live_sneakwalk`: double-tap sprint at tick 10, forward + sneak 34..63, forward to 93, stop).**
Before: FOV multiplier at t=14.16: 1.00000 | 1.01199; at 34.57: 1.15000 | 1.10744; sneaking, view-bob roll at t=44.8: +0.1074 | -0.0134 (phase kept
running; amplitude equal). After: all frames identical: `max |diff|` fov 8.2e-7, walk distance 5.0e-7, bob 5.0e-7, tilt 3.9e-9, transform (translate x/y, roll,
swing) 2.3e-6 over 752 frames (the port prints 6 decimals). Original during the 30 sneak ticks: walkDistance frozen at 3.4239, bob 0.1 -> 0.0354.

**Tests.** `scene_sim::tests::a_sneaking_player_adds_no_walk_distance_and_the_bobbing_follows_the_originals` (20 ticks of the original's live log).
`tools/scripts/check_sneak_walk_live.py` (GPU, PC) = the live comparison; `tests/mutants/p18d_sneak_walk.py` (6 mutants; 3 not listed: sneaking in the air,
strafing and the sneak that cancels a double tap are not in the scene). `Game::tick_world`'s call order needs a window: covered by the script only.

**Open.** The rest of `GameRenderer.tick` (`fogBrightness` target at the camera cell, `tickRain`, `skyDarkness`) also runs after the body's tick in
`Game::tick`, vanilla runs it before; only the FOV was moved (scope; fog / rain read the position, an effect of one tick at most).

**Alternatives.** Moving the whole `GameRenderer.tick` block (rejected: touches the pinned fog / rain scenes, not needed for the report).
