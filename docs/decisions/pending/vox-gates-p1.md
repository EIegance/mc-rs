# vox-gates-p1 (audit 1116 P1: findings 1, 2, 3, 4, 10)

- Close rule: a gate closes once its opener (entity id stored with the gate) is >= 1 block past the gate centre on the far side along the way
  through (or > 3 blocks away, gone, or 600 ticks passed), then waits while any mob or player overlaps the gate cell, at most 200 ticks.
  Bystanders no longer count. The old 100-tick cap is gone (the opener standing in the cell keeps it open: no flapping, finding 10).
- Gate cost: not a node cost (the search's g is squared distance with a squared heuristic, so +8 does nothing). A path that crosses a closed gate is
  compared with a second search that cannot pass gates: that one wins when it reaches the same cell and is at most 8 nodes longer
  (`GATE_DETOUR` in `world/ai.rs`). Costs one extra search only for gate-crossing paths of VOX walkers.
- Finding 2: `can_pass_gates` is no longer cleared by the goal stop. `vox_gate_pass_tick` (villager tick, outside an errand) keeps it while the
  villager stands in a closed space of at most 200 cells that has a closed gate in its wall (doors count as open), drops it outside, and also
  grants it to such a villager after a load (looked at every 100 ticks; every 10 while it has the ability).
- Finding 4: open gates are closed before a chunk unload and before save-all (also with a mob in the gate); an autosave closes all but a gate
  with a mob in it (it stays on the list). Not saved in the world: no format change, no COMPAT bump.
