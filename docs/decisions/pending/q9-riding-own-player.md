## D-pending: Q9 the own player while riding, and the horse jump bar

**What.** Playtest 3: (1) the own character stood with straight legs in F5 while sitting in a vehicle, (2) did not turn with a horse,
(3) there was no horse jump bar. One cause for the first two and the bar's invisibility: a server game never set `Entity.vehicle` of the
own body (`RemoteGame.vehicle` held the id, `body.base.vehicle` stayed `None`), so the renderer saw `isRiding() == false` (no sitting pose,
no body angle taken from a living vehicle) and the HUD (`riding_jump_progress`, mount health) looked the vehicle up in the client world's
`entity_map`, where a server game's entities are not (they live in `Remote.entities`).

**Port.**
- `game/remote.rs::tick_riding` (the riding branch of `tick_remote_body`, now a free function): sets `body.base.vehicle` each tick (cleared
  when not riding or when the vehicle is not among the server's entities), seats the body, runs the horse jump, sends the angles + input.
- `game/horse_jump.rs`: `InputClientPlayerEntity.tickMovement`'s `horseJumpTimer` / `horseJumpSize` / `var1 = input.jumping` (the key of the
  previous tick, tracked every tick, also off a horse), float math as in Java (`timer * 0.1F`, `0.8F + 2.0F / (timer - 9) * 0.1F`); a
  release sends `PlayerMovementActionPacket(player, 6, (int)(size * 100.0F))` inside the tick, before the input packets (`LocalClientPlayerEntity.tick`).
  The server side (`horse_set_jump_strength`, handler.rs) was ported before.
- HUD: `Game::entity_by_id` / `own_vehicle` find the vehicle in a server game's table (and a scene's entities); the jump bar and the mount
  health use them. The bar replaces the experience bar in any game mode (`isRidingRideableMob`), unchanged.
- `entity_render::rider_body_yaw`: the rider's body angle (vehicle's body lerp, within 85 degrees of the head) factored out of
  `render_living_with` so it can be tested; same code.

**Scenes** (new `SceneShot` keys `rideme=<N>` - `startRiding` of scene entity N on the camera's player - and `horsejump=<size>` -
`horseJumpSize` pinned): `ride_f5_cart`, `ride_f5_horse` (rider body follows the horse, head 60 degrees aside), `horse_jumpbar` (0.6):
0.000 % mismatch against the original. A rider's mount needs `rider` set in a scene (`set_scene_ride`) for the horse's reins; a cart needs
`nid=` (its render jitter reads the entity id).

**Alternatives.** Setting the vehicle only for rendering (a copy of the body at draw time): rejected, the HUD and `isRiding()` readers need
the real field. Sending the jump from the game loop instead of inside the ride tick: rejected, the packet order (19 before 12 / 27) is vanilla's.

**Evidence.** client tests `riding_own::*` (7), `horse_jump::tests::*` (5), `entity_model::tests::a_rider_sits_with_its_legs_forward_and_apart`:
450 passed; screens ride_f5_cart / ride_f5_horse / horse_jumpbar 0.000 %, ents_riding, ride_partial(_pig), view_back(_turn), hud_hotbar,
ents_horses, carts_pose, sim_walk_f5_2 still 0.000 %.

**Not ported / open.** `tickMovement` of a riding player runs the rest of `InputClientPlayerEntity.mobTick` (sprint double tap, flying toggle,
sneak eye offset) in vanilla; the port's riding branch skips it as before (not changed here).
