# vox-guard-fight-3: playtest 0.7.19 P19-V1..V5 (overhaul on only; off = vanilla)

Branch on `vox-guard-tactics` (dca09e745) + origin/main. User decisions of 2026-11-22 are in `docs/extensions/villagers/TACTICS.md` (creepers never the sword, a lit fuse
sends every guard out and back, every guard with a fletcher's bow shoots creepers and what only a bow reaches). Aimed at the root causes R1, R2, R4 of the Fable review
(`vox-combat-review.md`); no new per-guard map or timer (the rebuild with one fight record per guard follows).

- **R1 (V1, V3): the attack goal starts on its target, path or not** (`mobs.rs` MeleeAttack `canStart`, guards only): the schedule goal no longer walks a guard away from the
  monster it fights. Companion: on the 20-tick spread check a swordsman with no path, out of contact, re-checks the path; no way -> it lets the target go (the existing `unreach`
  note) and the pick takes one it can reach (`combat.rs` `vox_guard_target_keep`).
- **R2 (V1): contact first, strike in reach.** A monster after this guard within 3 blocks is 48 blocks cheaper in the pick (`CONTACT_BONUS`); a second blow does not turn a
  guard that is at its target (3 blocks, level: design section 10's item 22 rule, missing in the code); a guard whose target is out of reach strikes the weakest monster in its
  reach (`vox_guard_reach_strike`, every 4th tick with the blow ready; never a creeper or an enderman).
- **R4 (V5, V1): a creeper is a constraint, not a veto.** A fighting guard steps out only of a LIT fuse (9 blocks), straight back, one cell kept for the 30 ticks of a fuse
  (`BACK_KEEP_TICKS` 10 -> 30, the cell let go once it is not further from the creeper than the guard), positions and fuses read live instead of the 10-tick-old scan. A guard
  with no target still keeps 6.5 from an unlit one (as before).
- **V2 / V3 (decision 3):** for a guard with a bow kit a creeper, or a monster some guard has no way to (`unreach` record), with no bow on it yet is 24 blocks cheaper
  (`BOW_FIRST_BONUS`), and such a guard not striking its own target hands it over for one in bow range and sight. A creeper's share is counted in archers also when the bow
  guard holds the sword (it was +1000 "full" for a kit guard with the sword in hand: why kit guards rarely took creepers while fighting).
- **V4: siege mobs that are not zombies** (`threat/siege.rs` `apply_focus`): skeletons and witches get the villager target goal (raider: instead of the players; hunter: after
  them); a siege spider (old AI) takes the nearest villager or guard in sight within 16 (`old_ai.rs`, raider: only them, hunter: when no player); a steered mob waiting in
  ranks is released when a villager hit it or one is within 8 blocks (14 for skeletons / witches) in sight. Plain monsters are vanilla.
- **Kept on purpose:** the creeper alert of vox-guard-tactics (idle guards gather 9 blocks off on the village side: a screen, and it lifts the patrol leash so the bow guards
  come); the fletcher path (a bow and arrows in the post store = `flag::ARCHER`) is unchanged; it is tested end to end in `fletcher_tests` (walk + shoot).
- **Open:** the fletcher delivers one item per walk per day, so a village of N guards needs about N days before every post has a bow (not changed: a design question for
  the user). The bow-only hand-over looks only at monsters inside the bow guard's own detection box (no board yet: review slice 3).
- Tests: `fight3_tests.rs` (crowd, creeper + zombies, pillar, reach strike), `threat/siege.rs` `fight3_*` (siege skeleton / witch / spider unprovoked, plain mobs vanilla,
  the steered mob's engage check).
