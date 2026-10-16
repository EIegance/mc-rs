## D-pending: P18 movement / animation parity (user playtest 2) - what was a bug, what is vanilla

Method: the integrated client was driven by `--do` scripts (`MC_TRACE_*` prints in a scratch build, since removed) on the horse world of
`check_multiplayer_net.py` (`mp_net_ents`, a tame saddled horse) and a fresh creative world (a spawn-egg pig, a saddle), reading the
numbers per client tick. The screenshots named in the notes (`Pasted image ...`) are not in `.gib/Playtest 2 notes/`; the items were
judged from the numbers and the vanilla source.

**Fixed (client, `reference/` is the oracle; no server change):**
- *Ridden horses (c, d).* `HorseBaseEntity.moveRelative` on a client (`isMultiplayer`): a saddled horse with a rider takes
  `lastYaw = yaw = rider.yaw`, `pitch = rider.pitch * 0.5`, head and body with the yaw, `stepHeight` 1.0, `soundTicks = 0` when the
  rider's `forwardSpeed <= 0`, and does NOT travel (`setSpeed` / `super.moveRelative` are the server's): the packets move it, the walk
  is read off the distance they moved it. Any other horse has `stepHeight` 0.5 / `speedInAir` 0.02 and travels like a mob. The port ran the
  mob travel for every client horse (the server's velocity carried the ridden horse on between the packets) and the horse's yaw lagged the
  camera by the 3-step lerp (0 -> 30 -> 60 -> 90 in the trace; now 90 at once). `client_mobs.rs` (`horse_client_move_relative`,
  `ClientMobCtx.rider`), `entities.rs` (`own_look`, the rider of a horse: the local player, a remote player, a mob).
- *Rider input (c).* `LivingEntity.mobTick` multiplies `sidewaysSpeed` / `forwardSpeed` by 0.98F before `moveRelative`, and
  `LocalClientPlayerEntity.tick` sends the fields after that: `PlayerInputPacket` carries 0.98 (0.3 * 0.98 sneaking), not 1.0. The port
  sent 1.0, so the server's horse (and the client's boat prediction, `local_ride`) ran 2 % fast (z step 0.500 -> 0.490 a tick in the trace).
  `remote.rs::ride_input`.
- *A rider on a pig (d).* `PlayerEntity.rideTick`: `bodyYaw = pig.bodyYaw` for the local player too (remote riders had it): in the third
  person the rider's torso stayed at 0 while the pig turned. `third_person.rs::rider_body_on`.
- *Remote swing (e, other players and mobs).* `updateArmSwing` runs `getArmSwingDuration()` = 6 (haste / fatigue change it), swung again
  past half of it; the client table used 8 and 4. `entities.rs`.

**Not reproduced / vanilla:**
- (a) walking / running limbs: `walkAnimationSpeed += (min(1, 4 * sqrt(dx^2 + dz^2)) - walkAnimationSpeed) * 0.4F`,
  `walkAnimationProgress += walkAnimationSpeed` runs once per tick on every path (local body 0.8634 a tick walking, a cow 0.3, a remote
  player: `RemoteClientPlayerEntity.mobTick` has no `moveRelative`, so the second update is `tick`'s only one), and the models read
  `walk * 0.6662`. The server moves a cow 0.0729 a tick and the client shows the same average (no double drive by lerp + velocity).
  Left unchanged; if it still looks fast, the screenshot is needed.
- (b) crouch: vanilla has no eye-height lerp, only `eyeHeightSneakOffset` (0.2 set, `*= 0.4F` in every `move`): the eye goes down 0.08 in
  one tick and up 0.048, 0.019, 0.008 ... over the next ticks, drawn between `lastY` and `y` each frame. The trace shows exactly that
  (68.54 -> 68.588 -> 68.6072 -> 68.6149); `oracle_walk`'s sneak lanes compare the server's y through it.
- (e) own swing while riding: `ride_tick` (8cfd5ba, committed after the playtest) runs `updateArmSwing`; the trace on a pig and on the
  horse shows the swing counting 0..3 and restarting while the button is held, in survival and creative.

**Server side proven, unchanged:** the slide of a ridden horse. `ScenarioHorseglide` (suite `worldhorseglide`, `oracle_horseglide`: 14235
packets in 420 ticks identical) is `horseride` ridden with the inputs a real client sends (0.98), the key let go (the glide), a turn in
the middle of the glide, backwards (x 0.25), sideways only and a jump: the horse keeps its momentum exactly as the jar's. (`ScenarioHorseride`
kept `forward = 1.0` until the dismount, so a released key was not covered.) The golden stays in the VM overlay of the worktree
(`~/mcwt/s-agent-a654e5e3f1dea2bc5/oracle/golden-overlay`; land.py promotes it). `tools/scripts/oracle.py::compile_server_probe` compiled
`IntegratedProbe.java` (client jar only) against the server jar since spec slice 4, so no server suite could be captured: it now skips it
(the client-world compile keeps it).

**Open (not done):** the client's horse animations (rearing / grass / mouth) are derived in the renderer (`horse_progress`), so a rearing
client horse does not lift its rider (`HorseBaseEntity.updateRiderPositon` reads `lastAngryAnimationProgress`, 0 here).
Tests: `a_ridden_saddled_horse_...`, `a_horse_under_a_remote_player_...`, `a_remote_players_swing_lasts_six_ticks`, `a_riders_input_is_scaled_...`,
`the_body_of_a_rider_on_a_pig_is_the_pigs`; mutants `tests/mutants/p18_movement_animation.py`.
