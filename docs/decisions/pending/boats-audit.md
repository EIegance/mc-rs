# Boats audit (modern boats backport, `bp_boats`)

Ideas of modern `AbstractBoat` only (from knowledge, no code copied) against `bp_ext/boats.rs` + `world/boats_modern.rs` + `world/boats.rs`.
Heading = 1.6.4 yaw = modern yaw + 90. User 2026-11-11: "boats feel terrible, don't place in the direction you're facing, don't float up water".

## Differences that changed the feel (all FIXED on this branch)
1. **Placement yaw** `world/boats.rs:722`: 1.6.4 snaps to 90 degrees and its heading `(cos, sin)` points AWAY from the look (player yaw 0 looks +z, boat
   yaw -90 heads -z). Modern: yaw = the player's yaw exactly. Now `placement_heading` (`bp_ext/boats.rs:172`), `boats.rs:725`. Dispenser boats
   (`dispense.rs`, 333) likewise leave along the dispenser's facing.
2. **Water height under water** `boats_modern.rs:27,36`: modern's `FluidState.getHeight(level, pos)` is 1.0 when water is above; ours used 8/9 for every
   source cell. A boat whose bottom sat in a lower cell of a lake (rising, bobbing, pushed down) read "surface below my bottom" -> InAir -> fell back.
   Same error in the "top under water" test. Now `boat_water_height`.
3. **Submerged boats sank** `bp_ext/boats.rs:125` (`float`): modern's UnderWater adds 0.01 buoyancy against gravity (sinks at ~0.12/tick) and
   UnderFlowingWater only -0.0007 (hangs). Both now lift (`RISE` = 1.3 -> settles at ~0.12 blocks/tick up), so a boat 3 blocks under surfaces in ~30
   ticks and then settles at the rest depth. (User decision: floats up; modern would keep it down.)
4. **Air to water snap** `boats_modern.rs:96`: modern sets a boat that comes down onto the water onto the surface and zeroes its fall speed; ours let it
   plunge and bob. Now set to `REST_DEPTH` under the surface (this port's resting depth, not modern's 0.39), vy 0.

   The snap only applies to falls under 0.5 blocks/tick (about 3 blocks): a hard fall still plunges and splashes like 1.6.4 (`SNAP_MAX_FALL`).

## Decisions (pick-closest-to-spec)
- Submerged boats rise at ~0.12 blocks/tick (differs from modern, where they sink); tune `RISE` in `bp_ext/boats.rs`.
- Placement heading is not snapped (modern); dispensers use the facing.

## Same as modern (checked, no change)
- Controls `control()` (:102): left/right +-1 to `deltaRotation` (rate damped by the friction, 10 deg/tick top), creep 0.005 on a lone turn key, W 0.04,
  S 0.005, push along the heading; floating -> control -> move order.
- Frictions: water 0.9, under water 0.45, in air 0.9, on land the block's 0.6 (halved with a player aboard); top speed 0.4. Ice: 0.6 on purpose
  (user 2026-10-29, no ice gliding; `ground_friction` :160).
- Status detection (under / flowing / in water / on land / air), slice under the box for land.
- Camera follows the boat's turn, within 105 degrees (`camera_after_turn`); one rider (kept on purpose); 1.6.4 seat 0.4 along the heading; no break on
  bumps, punches drop the item.
- Client drives and sends `MCRS|Vehicle`; the server accepts within a token bucket, DESYNC-1/2 (the base of this work) correct refused moves.

## Not done (small ones left, listed)
- Paddles / paddle animation and sounds (kept out on purpose, no paddles).
- Modern ejects the rider after 60 ticks fully under water (now moot: the boat surfaces); a fall > 3 blocks onto land breaking the boat (user: nothing breaks).
- Passenger-turn: modern also turns the *rider* with `deltaRotation` on the server; here the client's camera does it.
- Bubble columns: not in 1.6.4.
