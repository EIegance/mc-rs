# vox-guard-fight-3: playtest 0.7.19 P19-V1..V5 (overhaul on only; off = vanilla)

Branch on `vox-guard-tactics` (dca09e745) + origin/main + `vox-fight-bench`. User decisions of 2026-11-22 are in `docs/extensions/villagers/TACTICS.md` (creepers never the
sword, a lit fuse sends every guard out and back, every guard with a fletcher's bow shoots creepers and what only a bow reaches). Aimed at R1, R2, R4 of the Fable review
(`vox-combat-review.md`); no new per-guard map or timer. Before / after numbers: `COMBAT-BENCH.md` "After vox-guard-fight-3".

- **R1 (V1, V3): a guard's attack goal starts on its target, path or not** (`mobs.rs` MeleeAttack `canStart`): the schedule goal no longer walks it away from the monster it
  fights. Companion: on the 20-tick spread check a swordsman with no path, out of contact, re-checks the path; none -> it lets the target go (the existing `unreach` note).
- **R2 (V1): contact first, strike in reach.** A monster after this guard within 3 blocks is 48 blocks cheaper in the pick (`CONTACT_BONUS`); a guard whose target is out of
  reach strikes the weakest monster in its reach (`vox_guard_reach_strike`, every 4th tick with the blow ready; never a creeper or an enderman). Tried and reverted: keeping
  the target against a second blow at 3 blocks (it broke D1, "a hit guard turns on its attacker", user 2026-11-18).
- **R4 (V5, V1): a creeper is a constraint, not a veto.** A fighting guard steps out only of a LIT fuse (9 blocks), straight back, one cell kept for the fuse (30 ticks, let go
  once not further than the guard), by the plain navigation (the villager walk's budget / retry left a guard standing in the blast); a guard with no target too (hook at the
  top of the schedule goal's tick). Creeper places and fuses are read live; the creeper scan reaches the village radius + 64 (a hunted guard was led out of the old +24 box and
  then ignored the fuse). A guard with no target still keeps 6.5 from an unlit creeper. **The creeper alert of vox-guard-tactics is removed** (it sent every guard to a cell
  9 blocks from a creeper only the bow guards may fight: in A6 a guard walked into the creeper on the way).
- **V2 / V3 (decision 3):** for a guard with a bow kit a creeper, or a monster some guard has no way to (`unreach` record), with no bow on it yet is 24 blocks cheaper
  (`BOW_FIRST_BONUS`), and such a guard not striking its own target hands it over for one in bow range and sight; a bow-only target is taken at any detected distance (it was
  22: the archer on the far side never came). A creeper's share counts archers also when the bow guard holds the sword (it was "full" +1000). A weapon swap made with no target
  (the tick of a hand-over) starts no 60-tick weapon hold (the bow guard had the sword while its creeper walked in).
- **V4: siege mobs that are not zombies** (`threat/siege.rs` `apply_focus`): skeletons and witches get the villager target goal (raider: instead of the players; hunter: after
  them); a siege spider (old AI) takes the nearest villager or guard in sight within 16 (`old_ai.rs`); a steered mob waiting in ranks is released when a villager hit it or one
  is within 8 blocks (14 for skeletons / witches) in sight. Plain monsters are vanilla. Bench: A11 `pas` also counts a spider's walk target (it read only attack targets).
- **Fletcher path:** unchanged and tested end to end (`fletcher_tests`: the walk to the post, the shot). Open: one delivery a day, so N posts need about N days for bows.
- **Open:** A2 (one guard, five zombies) still dies; A4 coverage, A8c (no bow) and the creeper laps of A6 / A5 wait for the board (review slices 3-5). Re-recorded on purpose:
  `town_bench` night-raid state.
- Tests: `fight3_tests.rs` (crowd, creeper + zombies, pillar, reach strike), `threat/siege.rs` `fight3_*` (4), the bench's tightened bands; updated: `vantage_tests`
  (a swordsman under the skeleton gives it up by `shun` or by `unreach`).
