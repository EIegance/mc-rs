# perf-srv-1125 (items 1 and 2 of fable-server-perf-1125)

Item 1, `ragdoll_pushes`: NOTHING TO DO. The finding was written against 1c9788ada; commit 7b787534c (ragdoll-audit-2, S8) already
replaced the whole-entity-map walk by `World::ragdoll_walkers_in_box` (`entities_in_box_of` with PLAYER | MOB over the section lists).
Current `ragdoll_pushes` queries the 2.4-block box only. No code change, nothing to measure against (the old walk is gone).

Item 2, LOD `pick_reads` (`mc-server/src/lod_service.rs`): LANDED on this branch.
- The loop looks at no more than `room + SCAN_PER_TICK` keys (a pick or a counted check per entry), in key order; the key
  `(Reverse(level), dist2, index)` is a total order, so `select_nth_unstable(room + 64 - 1)` + truncate + sort gives the same prefix as the
  full sort. The picked leave the queue with one in-place `retain` (picked indices sorted, a pointer) instead of rebuilding the
  `VecDeque` through a `HashSet<usize>`; the survivors keep their order, `queued` loses the same nodes.
- Proof: test `pick_reads_gives_the_same_picks_and_queue_as_the_full_sort` keeps the old function as a reference and compares, over 400
  random states (queues of 0..1500 on a 40x40 node grid, so many equal keys; forced waits, retry ticks, 0..24 reads pending, a ready
  rule that defers a third), the picks, the order of `ready` calls, the queue (incl. retry ticks) and the `queued` set.
- Measure (`LOD_PICK_BENCH=1`, test `pick_reads_bench`, ovh, tick-thread user instructions, 8 players each with a 4000-node queue
  shrinking over 40 ticks): old 16.56 M / 16.58 M per tick, new 4.60 M / 4.61 M per tick (-72 %, about -12 M instr/tick).
  Better than the audit's estimate of 3-5 M saved. Behaviour unchanged, no setting.
