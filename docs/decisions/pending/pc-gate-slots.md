# pc-gate-slots (user 2026-11-19)

- Default MCR_PC_GAME_SLOTS = 3. All sessions share the SAME highest-half cores at below-normal priority, so total agent CPU stays
  capped at half the machine (thermal rule kept).
- Benchmarks are exclusive: MCR_PC_BENCH=1 / `bench=True` / `bgproc.mark_bench()` / `pc_gate.py run --bench`. A bench waits at the queue
  head for all slots free, then writes ALL slot files (info has `"bench": true`). Queue tickets of benches are named `*.bench.q`
  (old code parses only the pid, so it still orders them). Normal takers behind a queued bench wait (FIFO, no bench starvation).
- Decision: normal sessions take the HIGHEST free slot, so slot 0 stays free for old one-slot gate code in other worktrees; old code
  sees a bench as a holder of slot 0 and waits. Old code cannot know about benches, so an old-code session may still start in slot 0
  while no bench is queued ahead of it; a bench then waits for it like for any session.
- Decision: a bench script started as a child of a normal session (inherits its slot via MCR_PC_GAME_HOLDER) is not exclusive (it
  cannot upgrade without deadlocking its parent); the gate logs a WARNING.
- Marked by `bgproc.mark_bench()` under `__main__`: every `*_bench.py` that reaches bgproc, rd80_*_ab.py, gpu_gate, stress, perf_bench,
  chunk_load_probe, far_ring_probe, cull_farm_pc, studio_bench (46 scripts). NOT marked: pgo_collect (profile collection), mesh_waste_probe
  (counts compiles), wg_gates (mixed size / perf / fuzz modes), check_*_live scripts (frame comparison, not timing).
- The memory note `pc-thermal` ("one PC game session at a time") is outdated; the coordinator should update it.
