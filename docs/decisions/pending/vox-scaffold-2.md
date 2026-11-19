# vox-scaffold-2: cleanup of abandoned scaffold pillars (review "scaffold MED 2")

- The flight rescue still teleports the mason down (kept: safe, rare). The fix is on the cleanup side, so any later mason finishes the job:
  - A mason up on its own pillar takes the village's other recorded dirt in reach, top-down, after its target (`scaf_alt_target`): an 8-high abandoned pillar costs
    one pillar of ~4 blocks of the cleaner's own, not one per block. No new target while a hostile is near or while already descending (stops a Work/Down flip-flop).
  - A cell no pillar can be planned for (or a walk to it given up) counts a failure (at most one per 400 ticks). After 2 the masons skip it (`vox_scaffold_wanted`,
    pick) and it crumbles (below). Failures are runtime only.
- Crumble (`vox_scaffold_stale_tick`, every 20 ticks, loaded village and chunk only): the list crumbles top-down, one block per 40 ticks, with the break sound and
  particles, when the village has had no adult mason for 3 minutes (NO_MASON_TICKS 3600; the wait restarts when one is seen), or a cell is given up. Chosen over
  "a guard or villager removes it": no new AI for non-masons, same visible result as the siege ramp dirt crumbling. A block the player built on is let go and kept;
  a block the player broke or replaced is already forgotten by the block hook.
- No settings, no save format change, no COMPAT bump. Tests: `scaffold::tests` (abandon x stage x ending, tall pillar cost, no mason, mason in town, player blocks,
  unloaded chunk, given-up cell) and `scaffold_tests` (end to end, new mason, no mason). Test world note: a world with no player stops ticking entities after
  1200 ticks, the e2e `run` resets it.
