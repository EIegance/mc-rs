# vox-fight-polish2: the scenes still worse than fight-3 after vox-fight-polish (overhaul only; off = vanilla)

Branch vox-fight-polish2. A/B: `FIGHT_AB` bits HOLD_KIT 4096, CROWD_MELEE 8192 (`combat.rs` `ab`); `FIGHT_IDLE=1` traces every idle tick.

Causes found (A/B of every polish bit, then traces):
- **A8b idle 2005 / A8a 746**: the swordsman's near cover in the skeleton's range, kept when a bow guard is on the board (polish part 4's exception).
  Fix: the hold 17 blocks out for every swordsman (HOLD_KIT). A8b idle -> 0, A8a -> 15, clear times unchanged (603 / 269).
- **A5 dmg/k 6.0**: the `Receive` crowd counted the idle creeper 5 blocks off, so the lone guard never received its zombie. Fix: a creeper is no crowd
  (CROWD_MELEE). dmg/k -> 4.3; cost: kill time 69 -> 74 (band 90; the guard waits for the zombie's last step).
- **A3 dmg/k 6.2**: polish part 5 (AIR, no unreach verdict off the ground). With it off A3 is 5.6 but its switches 0 -> 12 and A1/A4/A8a/A10 lose their wins.
  The old number came from an accident: a knocked-back guard dropped its target, stood, and the zombie walked into its blow. Not fixed (see below).
- **A4 idle 39**: a guard that fought in place (the contact rule) and is thrown up by the blow that met its killing one: in the air every path search fails
  (vanilla), the pick takes nothing for ~10 ticks, then the attack goal waits 4-10 ticks for its next search. Counted as idle. Not fixed.
- **A7 idle 66**: seed 5 (48 of it): the shaken guard reaches its patrol spot (`vox_hunt_step`) and stays there for the interval while the archer
  shoots the creeper 12-14 blocks off; without SHAKE it walks its round instead. Correct by the user rules (no sword on a creeper); not changed.

Tried and dropped (local branch `vox-fight-polish2-exp`): an edge receive (stand while the monster is within 0.3-1.0 past reach, any blow, crowd or not):
A2 kills 9 -> 13 and A3 dmg/k 5.8 at 0.6, but A9 clear 134 -> 142 (fight-3 131), A11 227 -> 233-253, A4 idle 65; a pick off the ground without a path
search (level melee only): A3 6.2 -> 5.9, clear 204 -> 190, but A4 idle 44 (band 40), A11 233; a re-search on landing: no gain. Worth a second look: the edge
receive in a crowd (A2) if A9 / A11 can be kept.

Bands: A5 dmg/k <= 5.5 (new), A8a idle <= 100 (new), A8b idle 4800 -> 100. None loosened.
