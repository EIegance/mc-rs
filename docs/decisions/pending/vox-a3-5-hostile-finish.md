# VOX A3-5 hostile finish (2026-11-14)

- **L3, L5, L8 were already fixed on main** (review-fixes commit 95422256d: `vox_hostile_mark(vi, own)`, the door row check in `vox_vault_ground`, the spawned id passed
  to `vox_hostile_spawned`); the audit's "still open" was stale. This slice adds regression tests for all three (`l3_`, `l5_`, `l8_` in `world/vox/hostile.rs`).
- **Post guards:** 2 loaded bandit guards (the ones nearest the post, flag `FLAG_POST` = 128, saved in `Flags`) hold the cell in front of the vault door
  (`post_of_vault`: 4 blocks north of the chest). Assigned at the first look and each dawn (a replacement for a dead holder comes at the next dawn; extra holders lose
  the flag). The schedule pick `PHASE_POST` (12) walks them there (reach 1.5) and the goal holds; the melee goal outranks it for a chase.
- **Leash 6:** a post guard takes a player as target only when the player is within 6 blocks of the post and the guard within 8 (`vox_bandit_may_target`, which also
  runs on the target-continue check): a player who leaves the leash drops the target and the guard walks back. Other guards keep the 16/24 hunt range.
- The ticking guard of the first look cannot be flagged (out of the map): the dawn does it. Conquest is unchanged (count of guards, post holders included).
- Off = vanilla: all of it behind `parts.hostile`; no RNG draws; no new packet, block or save field except bit 128 of the existing `Flags` (no COMPAT bump).
