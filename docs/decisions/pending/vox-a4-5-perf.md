# VOX A4-5 perf headroom (decisions)

- Path budget (`walk.rs`): 2 new searches per village per tick (const `PATH_BUDGET`, no setting), first refused first served (queue entries
  expire after 10 ticks without asking). A refused call returns false like the 20-tick retry wait (old path keeps walking) and counts as
  progress for the walk give-up. A walker outside every village record (radius + 16 of the centre) is not limited.
- Alarm look (`events.rs`): the monsters are listed once per tick (stamp: tick + entity count) in `rt.hostiles` and each village's look tests that
  list; the ringer scan (once per ring) is unchanged. No stagger of the 20-tick look: with the shared list it costs nothing.
- Found by profiling (perf cpu-clock on the VM, call graph): the steady cost of a dense town was `vox_claimed_by_other` (one 64 x 24 box scan of all
  villagers per workstation / bed candidate of each claim pass). `eval.rs` `vox_claimed` lists the villagers once per pass (same box test, same
  answers: test `the_claim_view_answers_like_the_box_scan`). Outcome hashes of the bench are unchanged.
- Dawn burst: the dawn queue's read budget counts block reads only, while an evaluation also scans the villagers around it 3 times. Each
  evaluation is now billed budget/8 (`DAWN_EVALS_PER_TICK`) on top, so at most 8 start per tick. Measured: the dawn peak of the 200 town fell
  (8.1 -> 6.0 ms under VM load; 4.6 ms quiet before) but 4-6 ms ticks remain at tod ~200-260 (1x200) and tod 602-614 (4x50): NOT explained, the
  target of 2 ms is not met. Next step: profile those ticks only (perf `--time` on a call-graph run of `TOWN_BENCH=dawn TOWN_END=24215`).
- Not done (other package's files): `schedule.rs` gather's `task % 20` social count runs in the same tick for every villager that started together
  (`vox_villagers_near`, 21 % of a town tick in the profile); staggering by entity id would spread it.
- The 2 us/villager steady target is not reachable from VOX: the same town with VOX off costs 3.3-4 us/villager (vanilla villager tick).
- The VMs `ibm`/`gcp` have no PMU (instructions 0): the town bench prints thread CPU time instead (inflated by other jobs; compare within one run).
