# vox-fight-rb23: combat rebuild slices 2 + 3 (overhaul only; off = vanilla). Finished on vox-fight-rb23b (2026-11-23)

Branch vox-fight-rb23b = vox-fight-rb23 (c268353d1, on vox-fight-rb1) + origin/main. Spec of the board: `COMBAT-BENCH.md` "Threat board"; numbers: "After vox-fight-rb23b".

- **A/B switch** (`combat.rs` `ab`, test-only, per thread): CONTACT=1, BOARD=2, STRIKE=4. `FIGHT_AB=1,2,7` on `voxfight_bench_table` (and with `VOXCOMBAT_REPORT`
  on the siege test) adds rows with those parts off; `FIGHT_SCENES`, `FIGHT_EVERY` (trace step), `FIGHT_SCENE_AT` (scene line for the shots); traces now list idle spells.
- **Slice 2**: `Contact` rule (a target within `CONTACT` = 3, level, is kept against a blow; else a blow from within 3 turns the guard; from further turns nobody);
  strike in reach at every ready blow, within 45 degrees of the look.
- **Slice 3**: `board.rs` threat board, minimal-change assignment, shares from the board, bow-only / creepers to kit guards.

rb23b fixes (each A/B-attributed on the bench; masks 8-64 were temporary experiment bits, removed):
1. A4 switches 25 -> 12: the board keeps its previous assignment (`prev`) for a guard whose target is not at its feet (commitment on the board, no per-guard
   timer); a threat is bow-only only when the failed search was made from within 16 blocks (`BOW_ONLY_NEAR`: far searches fail on the node budget: the A4 zombies 28
   blocks off counted as unreachable); threats beyond the pick's leash get nobody (`leash_out`, a kept one has `LEASH_SLACK`); no donor among engaged guards
   (8 blocks), except the user's bow-pull rule (not at its feet).
2. A2 kills 7 -> 9, dmg/k 18.5 -> 14.4: the target is kept against a blow only within `CONTACT` (3), not `CONTACT_HOLD` (4); the strike cone 90 -> 45 degrees.
3. Siege switches 0.112 -> 0.087: the 45-degree cone (a guard on its way struck zombies beside it, which turned on it and it on them).
4. A8c idle 5679 -> 4286 (A8a/b back to rb1): an assigned target needed no sight, so a swordsman in cover re-searched the ledge skeleton every 40 ticks and kept
   its cover forever; now an assigned target the guard found no way to within 600 ticks (`UNREACH_TRIED`, monster not moved) needs sight again.
5. SP15 panic (new on main: `Held` heavy parts): the board build read the picking guard's follow range through the entity map; the pick passes it in.

Decisions: urgency = flat distance to the nearest villager for every threat; the board needs no sight for its assignment (except 4.); alert cells, patrol hand-out
and the unreach/shun maps stay (slice 4). `town_bench` night-raid state re-recorded on purpose.
Worse than main within bands: A4 sw 11 -> 12, idle 3 -> 25; A11 sw 14 -> 21 (the first picks: every search in the first ticks of a bench scene fails - also on
main - so the guards bunch and the board then spreads them). Not investigated: that first-tick search failure (a bench spawn artefact, or real?).
Merge with main 2a9c129ae (door warden, places P1/P2, cleric minions): the warden hook runs after the fuse evade (a lit fuse first, then the door); wardens are
off the board (their own pick); minions are MOB-class, so neither guards nor threats on it; warden/rally ported to the fight record (`fights`, `Fight.back`).
town_bench: day state = main's, night raid re-recorded (rb1 + rb23 combat). Bench identical to the table before the merge.
Shots: `U:/mcwt/reports/shots/vox-fight-rb23/`.
