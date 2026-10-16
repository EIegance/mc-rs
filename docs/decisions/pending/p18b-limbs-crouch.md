## D-pending: P18b the local player's limbs swung twice a tick (fixed); the sneak camera is vanilla (proven by pixels)

**What.** The user's two P18 corrections, checked against the original client with live-physics scenes (`sim=`), not tick traces.

1. *Third person (F5): the local player's walking legs and arms swing too fast - real, fixed.* The body's own tick
   (`WalkClient::tick` -> `World::living_travel`, the end of `LivingEntity.travel`) swings the limbs once, and `third_person::pose_after`
   (run after it by `tick_remote_body` and the sandbox's `walk_body`) swung them again: `limbSwingAmount` took two 0.4 steps a tick and
   `limbSwing` gained the amount twice (1.727 a tick at a walk instead of 0.863). P18 compared the settled amount (0.8634 either way: the
   fixed point of both) and never the progress. `pose_after` no longer swings; `swing_limbs` is the limb step on its own, called by
   `ride_tick` (a rider's tick runs no travel of the port's, so it is the only swing there).
2. *First person: the eased crouch / rise - not reproduced, vanilla.* The original client, ticked for real on the same keys, gives the same
   eye as the port tick for tick: the sneak key sets `eyeHeightSneakOffset` to 0.2, `Entity.move` multiplies it by 0.4 first (0.08), the eye
   sinks 0.08 in one tick and after the key is let go rises 0.048, 0.0192, 0.0077 ... (`SIM` lines of the capture logs: y 5.62 -> 5.54 ->
   5.588 -> 5.6072 -> 5.61488). The frame draws `lastY + (y - lastY) * partial`: that is the whole of the smoothing (about one tick down,
   three up). No other source: `GameRenderer.transformCamera` adds `eyeHeight - 1.62` (0 for the local player), `Entity.move` has no step
   smoothing in this version (`ySize` of older versions is not in 1.6.4), `PlayerEntity.getEyeHeight` is a constant.

**How (the oracle).** `SceneShot` got `sim=<base>` / `simkeys=<tick>:<keys>;...` / `simfreeze=<n>`: the player is pinned until client tick `base`,
then ticks for real (gravity, `InputClientPlayerEntity.tick`, the integrated server behind it) with the keys down (`KeyBinding.pressed`),
and the client stops ticking after live tick `freeze`; the frame is drawn at the scene's partial tick. The port: `game/scene_sim.rs` ticks
its own body (`pose_before`, `WalkClient::tick`, `pose_after`, as `tick_remote_body`) on the scene's chunks, and `pin_camera` keeps that
body's `prev` / `pos` (the viewed game's own ticks would make the last place this one). Two harness traps found on the way: the scene's
y must be 1.62 above the floor *plus a hair* (`5.62 - 1.62F` is 3.9999999952: the box starts inside the grass and falls through it, the
server rubber-bands the player), and the walking FOV multiplier is 1.0 (the pinned scenes' 1.1 is the flying player's).

**Evidence.** Scenes (partial 0.5, `world=ents`): `sim_sneak_on1..3` (sneak down for 1, 2, 3 ticks), `sim_sneak_off1..3` (let go 1, 2, 3 ticks ago
after 10 down), `sim_walk_f5_2 / 5 / 9` (F5, forward for 2, 5, 9 ticks from rest). Before the fix the F5 scenes differed by 1.077 % /
1.287 % / 1.223 % of the pixels (max 143 / 167 / 167); after it all nine are 0.000 %. The sneak scenes were 0.000 % at their first run on the
live-tick path. Headless: `scene_sim::tests` (limbs once a tick on the real tick path, a ride tick once, the eye's 0.08 / 0.4 sequence).
Mutants: `tests/mutants/p18b_limbs_crouch.py`.

**Alternatives.** Smoothing the eye over more ticks (rejected: the oracle does not). Testing the limbs with a tick trace only (rejected: that
is what missed the double swing). A pinned-state scene for the walk (rejected: it proves the drawing, not the state a walk leaves).
