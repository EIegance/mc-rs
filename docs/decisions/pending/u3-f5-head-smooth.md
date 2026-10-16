## D-pending: U3 F5 head pitch / yaw follow the mouse (Entity.updateLocalPlayerCamera)

**What.** `Game::look` is now `Entity.updateLocalPlayerCamera` (GameRenderer.updateCameraAndRender, every frame): the angles move in
double math (`(float)(yaw + turn * 0.15)`, pitch clamped to +-90) and `lastYaw` / `lastPitch` move by the same amount. It is applied
to the camera fields (`Game.yaw/pitch/last_yaw/last_pitch`) and to the body (`base.yaw`, `living.pitch/last_yaw/last_pitch`), which is
the same entity in vanilla. `third_person::update_local_player_camera` is the one port.

**Why.** The body's angles were only written once per tick (`walk_body`: `b.base.yaw = self.yaw; b.living.pitch = self.pitch` before
`baseTick` made `lastPitch = pitch`), so the F5 model's head pitch (`lastPitch + (pitch - lastPitch) * t`) stepped at 20 Hz. In
vanilla the delta is added to the previous values too, so between ticks the lerp equals the live angle. The first person camera lerp
had the same lag (`last_yaw` fixed at the tick, `yaw` live). The head yaw is per tick in vanilla as well (`headYaw = yaw` in
`mobTick`, `lastHeadYaw` in `baseTick`): unchanged, lerped between ticks as in vanilla; body yaw likewise.

**Scenes.** `view_back_turn` / `view_front_turn`: F5 frames at partial 0.5 with `lastyaw=10 yaw=30 lastpitch=-5 pitch=25`; SceneShot
pins `headYaw = yaw`, `lastHeadYaw = lastYaw` for a `view=` scene with `lastyaw` (the original's tick makes both equal otherwise).
`scene_entities::own_player_at` takes the last angles (model: `last_head_yaw`, `last_pitch`). Both scenes 0.000%; with the last
angles dropped (negative control) 0.384% / 0.563% off. The live mouse path is covered by unit tests of the helper only (no
pixel oracle for the per-frame call: the original scene's partial tick is pinned).

**Alternatives.** Writing the body's angles from the camera in the render (a copy with `last = now`): hides the tick lerp of the
head yaw that vanilla has; rejected.

**Open.** `a_bobber_floats_in_a_pond_and_eases_towards_the_packets` (client unit test) failed 2 of 5 runs on GCP, passes alone:
not touched by this change.
