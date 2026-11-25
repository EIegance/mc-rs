# vox-hostile-fix (2026-11-25)
User: "hostile villages are kinda broken right now, they are too common and the hostile vilagers move extremely fast".

- **Rate measured before the change:** the real village start chunks (the 32-chunk grid, 200 seeds x 441 regions = 88200 starts) were hostile 4357 times:
  1 in 20.2 (per seed 10..33 of 441). That is the designed 1 in 20, so there was no bug in the hash; it was simply too frequent.
  **Decision (user 2026-11-25):** `hostile.one-in` default 40 (config, `ext_vox.rs`, hint "one new village in forty"). Measured after: 2178 / 88200 = 1 in 40.5.
  Deterministic by seed and start chunk, so an already generated village keeps its state (hostility is decided at its first post-process from the hash and saved).
  A village of an existing world that was marked by the 1-in-20 hash but not yet post-processed may turn non-hostile (only halves; none turns hostile).
- **Speed cause:** the bandit's melee goal used the skeleton's factor 1.2. The move control squares the factor on a villager's 0.5 base: about
  44 * (0.5 * 1.2)^2 = 15.8 blocks/s (measured 15.5), 4x a walking villager (0.6: 3.9) and 7x a zombie. Guards were fixed the same way (0.7.16) with
  `COMBAT_SPEED` 0.68; bandits now use it: 5.0 blocks/s while charging, quicker than a walk (3.9), not above a player's sprint (5.6). Walking and idle bandits use the vanilla villager goals (unchanged).
- Test `a_bandit_chases_at_a_guards_pace_not_sixteen_blocks_a_second` measures the old / walking / new pace over 50 ticks.
- No town-bench state changed. COMPAT not bumped (no id, packet or format change).
