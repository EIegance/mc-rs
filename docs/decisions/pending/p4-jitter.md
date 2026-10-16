## D-pending: P4 client jitter family (fishing line, item frames, riders in third person, the hand)

**What.** Five places drew from a previous-tick value that was not the one vanilla interpolates from:

1. *Billboards (the bobber, dropped items, xp orbs, fireballs, name tags)*: `EntityRenderDispatcher.prepare` sets `cameraYaw` /
   `cameraPitch` to the camera's `lastYaw + (yaw - lastYaw) * tickDelta` (and pitch), half a turn more in the front view; the port passed the
   raw `yaw` / `pitch` (the camera itself was lerped since 1cfd40a), so every sprite was off the camera's facing by up to a tick's turn
   and stepped at 20 Hz while the mouse turned. `Game::billboard_angles(partial)` (a sleeper keeps the old values: its bed gives them in
   vanilla, not ported here).
2. *Item frames*: `ItemFrameRenderer.renderDisplayItem` renders its item with `EntityRenderDispatcher.render(item, 0, 0, 0, 0, 0)`,
   tickDelta 0; the port used the frame's partial tick, so the item bobbed (`sin((age + t) / 10)`) and, for blocks, turned within each tick.
   Also the frame's borders are `Block.PLANKS.getSprite(1, 2)` (birch), not oak (found by the first frame scene).
3. *The local rider in the sandbox*: the body was mirrored into the world in the server's view (`y` = feet) and read back in the client's
   (`y` = eyes) with `lastY` left in the server's: the model, the fishing line (the thrower was the world's mirror: feet-based, angles
   frozen at the tick) and the camera of a rider drew from the feet up to the eyes each tick. `to_server_view` / `to_client_view` now move
   `lastY` with `y`; the rod's thrower is the body. Nothing ran the rider's own tick (`Entity.baseTick`: `lastX / Y / Z`, angles, arm swing,
   bobbing) while it rode, so `lastX` stayed where the ride began and the hand's swing stood still: `third_person::ride_tick`.
4. *The local rider on a server*: `update_position_and_angles` made every previous value the new one each tick (the model did not
   interpolate while its cart did); vanilla `rideTick` ticks the player, then `vehicle.updateRiderPositon()` = `setPosition`
   (`third_person::seat_rider`).
5. *The first person hand in the scene harness*: `renderHand` turns the lighting by the lerped `lastPitch / lastYaw`; a scene with
   `lastyaw` lit the hand with the unlerped ones (0.2 % of the frame, max 6 levels).

**Why / how verified.** Scenes between two ticks, captured from the original client and compared exactly: `fish_move_fp`, `fish_move_tp`,
`fish_move_tp_front` (player, angles and bobber moved), `frames_partial` (7 frames: block / sprite / layered items, rotations 0-3, empty),
`ride_partial`, `ride_partial_pig`; the port's `own_player_at` now takes the previous place (`lastx`) as the oracle's pin leaves it. Negative
controls: the old item-frame partial and the raw billboard angles each fail their scenes (0.17 % and 0.005 %). Unit tests
(`game::vehicles::tests`): the sandbox rider and the server rider stay on their seat at every partial tick, the arm swing and `lastAttack`
continue across the ride's ticks, the two views move `lastY` with `y`.

**Not found / left.** The hand in a minecart: every input of `renderHand` / `applyViewBobbing` (angles, eased angles, swing, bob, tilt, equip
height, walk distance) is continuous across ticks on the sandbox ride after the above, and no hand-specific read of the vehicle exists;
the swing standing still and the bob not dying away in a ride were the hand-side defects (fixed with 3 and 4). Frustum culling of entities
before drawing is not done by the render path (an item frame at the screen's edge is drawn where vanilla culls it: 6 px column); not touched.
`holder` (a lead held by the local player) still reads the mirror in the sandbox.
