## D-pending: perf-layer chunk fill order - a "fill gate" restores vanilla's nearest-first, view-first look (slice C2)

**Report** (user, 2026-10-17): with the performance layer chunks appear in strips (scanlines); vanilla fills nearest first, radially, probably
where you look first.

**Findings** (details and numbers: PERF.md section 15).
- Both orders in the port are already vanilla's: the server sends a square spiral, 5 chunks a tick (`ChunkMap.trackNewLoadedChunks`,
  `ServerPlayerEntity.tick`; `mc-server/src/chunk_map.rs`, `lib.rs`), and the client's `take_next` is `compileChunks` / `DirtyChunkSorter`
  (visible first, then the nearer, then the lower id). The layer changes neither.
- The strips are the spiral's legs: vanilla meshes slower than chunks arrive (a backlog of hundreds of columns, so the sorter chooses: a disc),
  the layer meshes at the arrival rate (no backlog: the picture follows the arrivals), and sections are compiled before the culling flag
  marks them invisible (94 % picked while flagged visible against 46-59 % in vanilla: view-first is lost).

**Change** (client, perf layer only; `fill_gate.rs`, `mesh_queue.rs`): a never-compiled section is held until no column that sorts before it is
still to come (distance within 1.15 x the nearest missing column the frustum sees; an invisible one waits for every missing visible column), or
the arrivals stop (250 ms), or 3 s, or it is within 16 blocks. Released with its original `seq`, so the pick is `take_next`'s. Launcher
setting "Chunk fill order" (Vanilla-like default / Fastest; `MC_FILL_ORDER=vanilla|fast`). `MC_MESH_ORDER_LOG`, `MC_CLIENT_MESH=vanilla` are
measuring aids (not vanilla, not in the launcher).

**Alternatives rejected.** (1) Throttling the layer to vanilla's 4 sections a frame: reproduces the order, loses the 3-5x fill speed
(31-35 s against 7-11 s). (2) Reordering the server's sends nearest-first: changes the packet stream (vanilla-identical today, proven by the
oracle suites) and cannot give view-first. (3) A fixed delay per section: does not shape the order. (4) Slack 1.0 (a perfect disc): holds the
window's corners to the end, a burst of 1684 sections in a frame (simulated); 1.15 keeps 0.985 of the correlation with a burst of 1067.

**Evidence.** Median of 2 rounds x 2 far teleports, PC, views 8 / 12 / 16: time until 99 % of the sections are compiled 3.1 / 6.8 / 10.3 s (old)
-> 3.7 / 7.1 / 10.9 s (new), vanilla meshing 9.4 / 31.3 / 35.3 s; frame p50 / p99 unchanged or better; steady fps equal; rank correlation of the
fill order with the vanilla-meshing client 0.92 / 0.79 / 0.73 (old) -> 0.90 / 0.87 / 0.85 (new; noise floor between two vanilla runs 0.86-0.99);
visible sections compiled at vanilla's pace (view 12: median 4.0 s vanilla, 3.2 old, 4.1 new), invisible ones 6.4 s instead of 28 s.
Unit: `the_gate_turns_the_spiral_into_a_disc` (rank correlation with the distance 0.937 -> 0.985; vanilla's pace 1.000),
`an_open_gate_is_no_gate` (random queues equal a gate-less queue), `a_closed_gate_holds_the_far_new_sections`, the scan tests; launcher test.
`screens.py all` with the layer 221 / 221 at 0.000 %; client + launcher 588, mc-server + mc-core 662 passed; clippy clean.

**Caveats.** At the join and when revisiting saved chunks the port's own vanilla mesher keeps up with the arrivals, so there its order is the
arrival order; the gate then makes it radial and view-first (what the original Java client, slower, shows), at +0.4-0.6 s. "Fastest" restores
the old behaviour. The window the gate expects is learned (see PERF.md 15.6).

**NOT_PORTED rows:** none.
