## D-pending: VK-R, the fishing line leaves the rod's tip (`rod_fix`)

**What.** A graphics key `rod_fix` (`gfx_options.rs`, launcher checkbox "Fishing line from the rod's tip"; `MC_GFX_ROD_FIX`): default `off` with
`renderer=gl` (exactly vanilla), `on` with `renderer=vulkan` (`default_rod_fix`; there is no Vulkan renderer yet, so the default is off today).
With it on, `FishingBobberRenderer`'s line (`entity_render.rs::render_bobber`) starts at the tip of the rod as drawn instead of vanilla's
approximate place. New module `rod_fix.rs` (matrix helpers, the tip table, the queue); `game/hand.rs` (`rod_hand_matrix`, `first_person_rod_tip`),
`equipment_render.rs::render_held` (third person), `game.rs::render_entities` (first person hook). Off runs none of it.

**How.**
- First person: the CPU copy of the hand pass's chain (`applyHurtCam`, `applyViewBobbing`, the `renderHand` lag, equip height, swing, the
  rod's 180 degree flip) times the sprite's own transform (`item_in_hand`) times the sprite's tip (pixel (14, 1.5) of the 16 x 16 rod picture).
  The tip's eye-space point is carried from the hand's projection (`getFov(.., false)`, 70) into the world's (`getFov(.., true)`) at the same
  screen place and depth (`x, y *= tan(fovWorld / 2) / tan(fovHand / 2)`), then through the inverse of the world camera's model-view
  (`cam_matrix::current`) into a camera-relative world point. `MC_ROD_FIX_CHECK=1` compares the CPU chain with GL's matrix at the rod each
  frame (largest difference 5e-8 on the three first person fish scenes).
- Third person and other players: `render_held` reads the model-view matrix at the item (arm transform, pose, sneak, swing) and applies the
  same inverse. In 1.6.4 the model holds a STICK while a bobber is out (`player_equip`), so the tip is the stick's (pixel (14, 2.5)).
- The line is queued (`rod_fix::queue_line`) and drawn in `entity_render::end()`, after every model reported its tip (a bobber may be drawn
  before its thrower). A thrower with no tip (model out of the view, another item) keeps vanilla's origin. The offset keeps vanilla's float
  rounding and its `+ 0.25` bobber raise.

**Why not alternatives.** Replaying the model parts on the CPU (setRotationAngles, sneak offsets) duplicates the biped model and rots;
reading the matrix where the model draws is exact by construction. Reading last frame's tip lags one frame when moving. Using the world
projection for the hand's tip (no FOV conversion) would put the line start in the wrong place on the screen whenever FOV != 70.

**Evidence.** `fish_*` scenes (9) 0.000 % with the option off (`screens.py all`); on-vs-off screenshots in
`docs/reports/vk-choices/rod-fix/` (write-up `docs/reports/vk-choices/rod-fix.md`, CROSSROADS rod-fix); unit tests in `rod_fix.rs` (matrix
calls, inverse, tip transform against a hand calculation, projection conversion keeps the NDC, queue), `game/hand.rs` (the chain's rest pose
against a hand calculation, equip / swing / bobbing / lag / hurt tilt), `gfx_options.rs`, launcher `game.rs`.

**Open.** Riding / boats are drawn by the same model path (not exercised: the scene tool puts the camera player on a vehicle only for
`rideme`).
