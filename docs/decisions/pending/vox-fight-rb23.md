# vox-fight-rb23: combat rebuild slices 2 + 3 (overhaul only; off = vanilla). STATUS: NOT READY TO LAND (bands fail, see below)

Branch on vox-fight-rb1 (43ac622cd) + origin/main. Spec of the board: `COMBAT-BENCH.md` "Threat board".

- **A/B switch** (`combat.rs` `ab`, test-only, per thread): CONTACT=1, BOARD=2, STRIKE=4. `FIGHT_AB=1,2,7` on `voxfight_bench_table` adds a row per mask
  (same thread); `FIGHT_SCENES=A2,A4` filters; `FIGHT_BENCH=2` traces target switches and the boards at t12 / t32. The old D1 revenge tests run with mask 7.
- **Slice 2**: `Contact` rule in `vox_guard_keeps_focus` (target within 4 blocks, level: kept; else a blow from within 3 turns the guard; a blow from further turns
  nobody with a target); `HIT_STICKY` replaced by the same rule; no commitment map. Strike in reach at every ready blow, in front (90 degrees).
- **Slice 3**: `board.rs`: boards built by the menace scan (and on demand when a guard's pick finds itself on none), minimal-change assignment (a guard keeps
  its target; a threat with nobody takes a free guard, one of a pair not yet engaged, or one whose threat is 8 blocks further from the villagers; bow-only /
  creepers only to kit guards, nearest one pulled), cands from the board (no per-guard box queries), hand-over only when the board knew the target.

Bench (merged main, all on vs mask 7 = the rb1 logic on this main):
A4 uncov 525 -> 131, clear 270 -> 244; A11 clear 273 -> 250; A3 clear 219 -> 186, sw 15 -> 14; others equal. Fails: A2 kills 9 -> 7 and dmg/k 14.4 -> 18.5
(each of Contact and Strike alone costs it; only both off gives 9), A4 sw 12 -> 25 (band 18), A8c idle 4286 -> 5679 (band 4800; A8a/b swordsman walks less,
cause not found), `voxcombat_siege` switches/s 0.103 (limit 0.1), `town_bench` state hash (expected: behaviour changed; update EXPECTED_STATE[2] once settled).

Decisions: urgency = flat distance to the nearest villager for every threat (not only those hunting one); the board needs no sight for its assignment;
alert cells, patrol hand-out and the unreach/shun maps stay (slice 4).
Open: A2 (try: turn on the attacker when the target is out of sword reach and the attacker in it), A4 switches (paths to the far side fail: the board moves
guards off unreachable zombies), A8c idle (A/B with mask 2 on A8a/A8c first).
