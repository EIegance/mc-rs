# RD80-CPU-2: client CPU at render distance 80, slice 2 (worker copies)

Source: `U:/mcwt/reports/client-rd80-cpu-audit.md` items 2 and 6. Results: `U:/mcwt/reports/rd80-cpu-2.md`. Same picture, no setting (the worker's data is
the same data, delivered as changes).

Decisions:
- Graph walk (item 2): the worker keeps `WindowMirror` (origins + a `VisTable`). A job carries `WindowDelta::Patch` (slot, origin, vis of the slots changed since the last
  job; `MirrorLog` marks them in `refresh_slot_to` and `move_slot`) or `Full` (first job, a new window `reload`, a new seam rule, the main-thread `sync` walk). The audit sketched
  "send the torus axes and derive the origins"; not done for the graph: the walk needs the slots' vis anyway, and per-slot origin deltas cost the same as the vis ones.
- `Done.vis` (read on the main thread by `unreached`) must stay the table the walk was made from, so the table is chunked (1024 slots per `Arc`, copy on write): keeping a
  finished walk's table costs 405 `Arc`s, and dropping it on the main thread no longer decrements 414k `SectionVis` counts.
- Re-sort (item 6): the worker keeps the origins (rebuilt from the torus axes each job, no origin copy), the layer mask (patched by `changed`, the slots whose has-a-list bit
  flipped) and its last order (not sent again while `order_synced`: the answer was taken and `sorted` not written since). `changed` is now kept between jobs (it is the next
  job's patch AND the adoption's patch), so `adopt_sort` no longer clears it.
- Kill switches (same exe A/B, `MC_CP3_OFF`): `graphmirror` and `sortmirror` send everything with each job, as before. A in the A/B is that path of the same exe (so the
  rest of the code is identical); the old `Done.vis` Vec clone is not kept for it.
- New frame-log spans `graph_job`, `sort_snap` (in `stress.py` SPANS); counters `#graph_delta`, `#sort_delta` (slots sent per job).
- No setting, no COMPAT bump (client only).
