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
