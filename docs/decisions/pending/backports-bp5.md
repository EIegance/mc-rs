# Backports BP-5 (Mobs and combat): choices made

Spec: `docs/extensions/backports/PLAN.md` items 17-20 and the user answers 6, 8, 9. Code: `mc-core/src/bp_ext/{tempt,arrow,rod,explosion}.rs` plus hooks in
`world/{mobs,projectiles,fishing,explosion,vehicles}.rs`; tests `world/bp5_tests.rs`. All four are server-side only: no `MCRS|Ext` bit, no client change.

- **Tempt (answer 6)**: modern's `TemptGoal.stop()` still sets `calmDown = 100`, but the user's complaint is exactly that pause ("don't start refollowing you for a
  while"), so with `bp_tempt` on the goal has no pause: it starts again at the selector's next check (every 3 ticks). Range 10, stop distance 2.5 and the speeds are
  1.6.4's = modern's, so no "speed boost" was added (the brief's mention has no counterpart in modern's goal). Modern's selector is the nearest player *holding the
  food* (a nearer player with an empty hand no longer hides you); done for every tempt goal incl. the ocelot's. Food lists: chicken wheat/melon/pumpkin seeds, pig
  carrot + potato (+ carrot on a stick as before), horses (all kinds: donkey, mule) golden carrot and golden apple at speed 1.25, priority 3 (new goals, only while
  on), cow / sheep / mooshroom wheat. Following only: breeding food is not widened.
- **Arrow (answer 8)**: arrows from a player's bow only. The shooter's movement = position change over the player's last tick (`prev_*` -> current), added after
  the spread; y only when not on the ground (modern). A component over 4 blocks in a tick is taken as a teleport and adds nothing. Damage code untouched
  (`ceil(speed * damage)` already uses the speed); the critical bonus draw is unchanged. Dispensers and mobs' arrows are not changed.
- **Rod pull**: with `bp_rod_pull` the hooked entity gets modern's `(thrower - hook) * 0.1` WITHOUT 1.6.4's `sqrt(d) * 0.08` lift (modern has none), for animals
  too (the plan said "use the modern formula"); a hooked player additionally gets `damaged = true` so the tracker sends packet 28 to it. Whether a player can be
  hooked is 1.6.4's `takeDamage(thrown, 0)` result, i.e. PvP off hooks no player. The fish a catch throws to the player keeps its lift.
- **Explosions (answer 9)**: primed TNT (also chain-primed), TNT minecarts, creepers (powered too) drop chance 1.0; the `nextFloat` of the drop test is still drawn.
  Done by a one-shot flag (`World::explosion_drop_all_next`) set by those three call sites and taken by the next `explode_full`, so a blast set off inside
  (end crystal, another source) and ghasts, withers, beds stay `1 / power`.
- Not done: nothing seen in game (no local build allowed); the horse tempt goal could change how tamed horses idle near a player holding golden food (they follow).

## Item 2 re-scoped (user 2026-10-29): velocity damage like modern, and faster skeleton arrows with the DMD level
- **(a) What differs from modern**: nothing in the damage. `arrow_tick` computes `ceil(sqrt(vx^2+vy^2+vz^2) * damage)` from the velocity at the moment of
  the hit (crit bonus `nextInt(dmg/2+2)` after), nothing is clamped (modern clamps the product to `i32::MAX`; the cast here saturates the same), and explosions
  already push arrows (`Explosion.damageEntities` adds the knockback to every entity in range, arrows included), so an arrow flying through a TNT blast leaves
  faster and hits harder as in modern. Pistons and water do not change an arrow's velocity in either version. The only missing piece was the shooter's own
  movement, which `bp_arrow_momentum` adds (see above). No test for the TNT case (user: not needed).
- **(b) Skeleton arrow speed**: a new DMD section `arrow-speed.*` in `mob-difficulty.properties` (`DmdConfig`, default on, a skeleton only; bursts and the
  normal shot alike). Launch speed = `1.6 * (1 + bonus)`, `bonus = max * x / (x + half)`, `x = level - start` (the shared curve of design section 3).
  Defaults `start 10, max 0.5, half 40`: 1.0x up to level 10, +10 % at 20, +17 % at 30, +21 % at 40, +28 % at 60, +35 % at 100, never above +50 %. The max and half are
  chosen smaller-growing than speed/damage (half 30) because the arrow already carries `damage.arrows` (+25 % at 30), and damage is ceil(speed * damage), so
  both multiply: at level 100 about 1.35 x 1.38 = 1.9x the vanilla arrow damage. A factor of 1.0 is skipped, not multiplied (vanilla bit for bit). The improved aim
  (`aim.*`) gets the real speed in `DmdAim.speed` and solves its flight for it. No test (user: not needed).

## Rod playtest fixes (user 2026-10-29), behind `bp_rod_pull`
- **Hooked bobber glued to its mob**: 1.6.4 has the server move the bobber to 80 % of the hooked entity's height each tick and the client only sees the tracker's
  position packets (every 3 ticks, eased over 3 steps), so it trails a moving mob and jitters on one bobbing in water. New channel `MCRS|Hook`
  (`mc_net::hook_channel`, `[1][bobber nid][hooked nid or -1]`) sent to a bobber's trackers when its hook changes and to a player who starts tracking a hooked
  bobber; nothing is sent with the switch off. The client sets `hooked_entity` on its bobber and `render_bobber` (and the line's end) use the hooked entity's
  position interpolated with the frame's partial tick plus 0.8 of its height. No `MCRS|Ext` bit: the message exists only when the server's switch is on.
- **Primed TNT can be hooked**: the bobber's hit test skipped entities without a collision box (TNT has none); with the switch on a TNT is hooked
  unconditionally (no damage call) and reeling pulls it with the same modern formula; its velocity is marked for the tracker at once.
