# DMD-7 parkour leap: decisions (builder, 2026-10-26)

1. Landing search uses the port's collision boxes (`get_collisions` on thin probes) instead of the mod's block classes
   (OPEN / BLOCKED / ...): brink = last point with a floor before the first column without one; walls = a body-sized
   box hit; landing top = highest collision box top in the column within +1.0625 / -3 of the feet with headroom for the
   mob; hazards by block id (lava 10/11, fire 51, cactus 81, fence/gate/wall 85/107/113/139 as landing ground; lava or
   cactus in a gap column = no jump over it). Fire in a gap is allowed (the mod's rule), fire as landing is not.
2. "Gap before the landing": a landing column counts only if a column between the brink and it has no standing place or one
   at least 0.9 lower. Without it a mob would "leap" into a shallow pit the path finder can walk through anyway.
3. A landing must bring the mob at least 1 block closer to the target (horizontal); the mod has no such test.
4. Head clearance: no `ray_trace` as the design said; the real-physics simulation (`move_collide` on a copy of the mob,
   run at the low and the high end of the speed noise) catches ceilings and walls, and the landing needs headroom.
5. Speed: smallest 0.01 step that lands in free flight, x (1 + speed-noise) so the low noise end still lands; the sim bumps
   it up to 3 x 5 % when it falls short. Acceptance `<= speed_attribute * max-speed-factor` is tested on the smallest speed.
6. Take-off tick: the leap tick has no forward input (the mob is still on the ground: the ground acceleration of a 1.0 input
   would add a whole block per tick); air phase: full forward input only while not on the ground.
7. Plan is made again at the brink from where the mob really stands (it may overshoot the brink point by 0.1); if it no
   longer lands, the leap is dropped and the countdown restarts.
8. The extension's Random is drawn once per leap, and only when `parkour.speed-noise > 0` (noise 0 = no draw).
9. Counters `DmdWorld.parkour_searches` / `parkour_leaps` (tests and the bench read them); `dmd_tick_bench.py --parkour-ab`
   and `perf_probe --no-parkour` compare parkour on against the extension with parkour off.
