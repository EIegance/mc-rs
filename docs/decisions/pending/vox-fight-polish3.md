# vox-fight-polish3: the three scenes still worse than fight-3 (overhaul only; off = vanilla)

Branch vox-fight-polish3. No game code changed: the fight bench's `idle` measure and bands only (`fight_bench_tests.rs`).

- **A7 idle 66 (30) -> 0, A5 2367 -> 0, A6 59 -> 0**: the 48 of seed 5 was a guard that was not hunted, standing at its spot 12-14 blocks from the creeper the archer
  was shooting (trace `FIGHT_IDLE=1`). A swordsman may not engage a creeper (user rule), so there is nothing to re-engage: the behaviour is right and `idle` now
  counts a monster only if the guard may fight it (a creeper only for an archer).
- **A4 idle 39 (3) -> 16**: the trace is a guard that fought in place (the `Contact` rule), killed its zombie, and was thrown up by the blow that met the killing one:
  9 ticks in the air (no goal runs, no search can find a path: vanilla), landing, 2 ticks to the next pick. Fight-3's guards walked while they fought, so the
  40-tick "still" window never held. Airborne ticks are no longer counted; the 4 ticks after the landing stay. Tried to cut those: the target goal makes no search in
  the air (the failed one cached a verdict for 10-14 ticks): no change after tick 100 (A4 idle 45).
- **A3 dmg/k 6.2 (5.6): not fixed.** The polish AIR rule has three parts (spread-check search, attacker-reach search, the unreachable verdict `vox_unreach_note`);
  split by test bits, only the verdict matters: with it noted off the ground A3 is 5.6 but A1 clear 77 -> 92, A4 sw 2 -> 10 / uncov 120 -> 159, A8a clear 269 -> 428,
  A10 66-74 -> 74-77 (A4 sw band 6 would break). Variants tried, all worse or equal: the verdict only for a guard in a crowd of melee monsters (A3 6.4, A4 idle 50,
  A11 clear 231); a thrown-back guard in a crowd holds its ground for the monster that follows (`Receive` for a hurt guard: A3 6.1, A4 dmg/k 5.0, idle 77);
  no path search for a guard in the air (A3 6.0, clear 180, A4 idle 17, but A8a clear 269 -> 628, A11 227 -> 290; restricted to a hurt guard or after tick 100 the
  gain is gone). The 5.6 was an accident (a thrown guard dropped its target and stood); the difference (26 health over 40 kills) is within the noise of any change to the
  scene. Left at 6.2, band 9.0 unchanged.
