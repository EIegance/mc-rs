# PT9 DMD batch: skeleton aim, properties order, parkour redo (builder, 2026-10-26)

1. SKELAIM, finding: below the unlock level DMD changes nothing about the shot (test: first 4 arrows bit-identical off / on at
   level 10, 30, 44 and with `aim.enabled=false`, at 6 and 12 blocks, with the skeleton unable to walk). The feel of a worse aim
   is not from the shot code (guesses, untested: the speed bonus moves the skeleton during its 20 ticks of sight, the damage bonus
   makes each hit count more).
2. Vanilla 1.6.4 already aims at 1/3 of the height with `0.2 * distance` for gravity (= the "modern" aim of the brief), so
   "improved aim" = lead + the launch angle from a simulation of the arrow (the 0.2 guess leaves vanilla arrows ~1.5 blocks
   over a head at 13 blocks: 10 of 30 hit a standing player, 29 of 30 with the simulation) + a smaller spread. The aim height
   stays 1/3 as decided.
3. Spread: the reduction curve starts at level 0, not at the unlock level (`max * level / (level + half)`, max 0.8, half 30), so
   the spread is already 0.6 x vanilla at level 30. Reason: with an unreduced spread (sigma ~0.6 blocks at 13 blocks) even a
   perfect lead hit only ~60 %. Defaults to taste: `aim.lead-strength` 1.0, `aim.max-lead` 4 blocks.
4. Hit rate (normal difficulty, 13 blocks, walking sideways, 40 arrows): vanilla 3, improved 31, improved without lead 5.
5. PROPS: the blast keys now follow the lunge keys under one section header "Creeper"; the aim keys sit in a new "Skeleton aim"
   section before "Skeleton burst". Existing files are not rewritten (missing keys are appended, as before); order on read is free.
6. PARKOUR: new key `parkour.max-drop` (16). A drop costs ceil(drop - 3); a mob takes it only up to half its health (not a key).
   Vanilla's path finder already walks a healthy mob down ~16 blocks (safe fall = health - 6.6 + 3, 1.6.4 `getMaxSafePointTolerance`), so
   the drop matters for wounded mobs. Targets more than 4 blocks above / below are not acquired in vanilla (search box 4.0 in y); a
   mob that already chases keeps its target, so the tests let the zombie see the player first.
7. `parkour.max-attempt-ticks` now covers the walk to the take-off cell too: 12 more ticks per block of the flood's route.
8. The take-off cell flood (radius 8, 200 cells, 6 take-off cells searched, 10 waypoints) is my own addition to the mod's search
   (the mod only jumps from where the mob stands); it makes "round an obstacle, then jump" work. Cost: 0.044 ms per search
   (searching every tick at a lava brink: 0.164 ms vs 0.120 ms per tick); the perf_probe busy phase (60 mobs, level 60): 4 searches
   in 1200 ticks, tick 12.43 ms with parkour vs 13.53 ms without (noise).
9. Walk-off launch uses a hop of 0.1 (the mod's `leapTowards`), not the ground velocity: the old code left the mob on the ground
   under friction. The jump is chosen only if the walk-off cannot make it at `speed * max-speed-factor`.
