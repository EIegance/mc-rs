# PT22-RAG: ragdoll fixes from the 0.7.22 playtest

Setting: unchanged (`ragdoll-physics`, Mobs > Ragdolls, default ON). Off = the RD-1 local collapse as before. `mc_update::COMPAT` 55 -> 56
(the collapse message may now carry the pose).

- **R1 seed** (protocol): `MCRS|Ragdoll` v2 collapse gains an optional 90-byte form: model yaw, speed (blocks/tick) and the six part angles of the
  model as drawn (walk cycle, head turn, held item arm). The short form still works (an older client: standing pose, the server's own speed).
  The server keeps the model's pivots and only takes the angles, so the joint anchors always meet; the speed is limited to what a player can do
  (1.0 horizontal, 4 down, 1 up). The random slump spin is 0.4x when a pose is given. Humanoid mob corpses (zombie, pigman, skeleton) start in
  the walk cycle of the mob's own limb swing (zombie and pigman: arms up); box corpses carry the mob's motion as before. Not done: angular speed
  of the limbs (the swing's velocity); only the body's linear speed is carried.
- **R1 cause and shots**: the server took the speed from the entity's `prev_x`, which is not a usable last position, so a collapse always started
  at rest (the old `all |v| < 4 else 0` check dropped it) and the pose was the standing one. Now the client sends the game's own last move and the
  drawn pose; the server tips the torso forward over the feet in the direction of the walk (spin up to 2 rad/s from the walk speed, on top of the
  0.4x slump), so the head ends ahead of the feet. The client's head turn is wrapped to half a turn. Shots (own player, F5 view, collapse at a
  walk of 0.2 blocks/tick): `U:/mcwt/reports/pt22-rag/ragdoll-walk-0..6.png` (scenario `ragdoll_walk` of `tools/scripts/check_multiplayer_net.py`).
- **R3 exit**: `stand_spot` no longer accepts a spot a hair inside the floor (a player whose box is 1 mm in a block cannot move sideways):
  penetration is checked from the feet exactly, a hair stands `STAND_LIFT` (3 cm) higher; the search goes up, then half a block aside (sides,
  corners), then a block aside. The cause was not reproducible without the client; this is the one I could find in the logic.
- **R4 damage**: the fall damage is now due on every hard stop of the torso (it shed more than 0.3 blocks/tick of downward speed) whichever part
  touched first, and on a slow rest (any part, not only torso and legs). A hard stop counts the larger of the fall distance since the last
  contact and the speed's equivalent fall (`v^2 / 2g`): a high bounce or a tumble down a slope hurts like the fall it equals. A plain single
  impact keeps vanilla's `ceil(fall - 3)` (the equivalent is never larger than the real fall).
- **R5 water**: floating slowly in water (torso < 0.3 blocks/tick, spin < 0.6 rad/tick) lets the get-up through (deep water has no block to rest
  on and the body never sleeps there); water angular damping 2 -> 5.5, linear 3 -> 3.5.
- **R2 arms**: the shoulder joints keep contacts on (arm against torso); the neck and the hips overlap their parent by design and stay off.
- **R7 weight / sounds**: gravity 32 -> 34, masses x1.25, angular damping 0.6 -> 0.8, restitution 0.05 -> 0.02. Impact sounds: the step sound of
  the block a part changed speed against (> 0.12 blocks/tick), volume `block volume * (0.1 + 0.35 * speed)` capped at 0.45, pitch x0.8, at most
  one per 4 ticks per body, for players and corpses; heard by the owner as well.
- **R6 water entry**: not reproduced. A body dropped 26 blocks into a pool, in the physics alone (`diag`: it falls 1.8 blocks/tick, slows in
  the water over 9 blocks, then rises) and in a real `Server` with a real pool (`a_body_dropped_into_a_pool_falls_into_the_water`: no standing
  still above the water, the entity is where the body is) never hangs above the surface. What I changed on the way: a part is in the water by the
  share of five height samples under the surface (buoyancy and drag scale with it; before, a part switched between in and out at the surface, which
  is also the water flop of R5), and the surface is the drawn one, a ninth of a block under the cell's top (before, a floating body rode about
  0.1 above the visible water). The client side (own entity and F5 camera in water) was not looked at: if the freeze is still there it is
  probably there.
- **Gravity**: 34 (from 32) is a guess at "a tiny bit more weight". Measured on a feet-first drop (3 heights x 8 seeds, bounce = highest rise of
  the torso after the first landing): mean 1.29 blocks (max 4.3) at 34, mean 1.68 (max 5.4) at 32: the body bounces a lot either way (the
  limbs act as a spring); not touched, a candidate for a later pass.
