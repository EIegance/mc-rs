# vox-fight-left: leftovers of the guard combat bench (overhaul only; no code change)

Bench rerun on origin/main d59f3e128 (`voxfight_bench_table`, FIGHT_BENCH=1, ovh). The numbers named in the brief (A5 dmg/k 6.0, A4 idle 39, A7 idle 66,
A8b idle 2005) are the table "After vox-fight-polish"; polish2 and polish3 already changed them, so nothing is left to fix there:

| scn | polish table | now (main) | fight-3 |
|-----|--------------|-----------|---------|
| A3 dmg/k | 6.2 | 6.2 | 5.6 |
| A5 dmg/k | 6.0 | 4.3 | 5.6 |
| A4 idle | 39 | 16 | 3 |
| A7 idle | 66 | 0 | 30 |
| A8b idle | 2005 | 0 | 1517 |

- **A8b idle 2005 -> 0**: it was a real gap (swordsmen advancing into a ledge skeleton's range and standing); polish2's hold out of the skeleton's range fixed it.
- **A4 idle 16, A7 idle 0**: measure artefacts, not behaviour (a guard in the air cannot act; a swordsman may not hit a creeper). polish3.
- **A3 dmg/k 6.2 vs 5.6: not a behaviour gap.** polish3 tried the three AIR-rule parts and three more variants (see vox-fight-polish3.md); every one made
  A1/A4/A8a/A11 worse for 0.1-0.6 on A3. The fight-3 5.6 came from a thrown-back guard dropping its target and standing still, which the contact rule no longer
  allows. 24 health over 40 kills; no guard dies (gd 0) and no band moves. No band loosened, measure unchanged.
