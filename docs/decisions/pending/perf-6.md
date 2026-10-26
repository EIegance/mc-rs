# PERF-6: box scans skip air / liquid-free sections

Lossless, in core (no setting, no perf-layer gate): results, result order and chunk loads equal the plain scans.

- `Section.liquid` (water / lava blocks, ids 8..=11, pinned to the block table by a test) beside `non_air`; updated in
  `set_block` and `validate_block_counters` (every writer of `Section.blocks` in server code goes through them; the client
  recounts after a chunk packet and does not use the counters).
- `contains_material`, `apply_liquid_drag` (shared `scan_box_cells`, `items.rs`) and `block_collisions_list`
  (`entities.rs`) skip a (x, section, z-chunk) row whose section is absent / empty (collisions: non_air == 0; material
  scans: no liquid for water / lava, non_air == 0 for any other material).
- Chunk loads: a row's probe calls `get_block` of the row's first cell when the chunk is not loaded, which is the cell the
  plain scan loads it at. A box inside one chunk column probes once per section; a box across chunk columns probes per `y`
  row in z order (same load order, same early return of `contains_material`).
- Collisions look the section up afresh per section (not per column or per call), because the fence / stairs helpers may
  load a neighbour chunk, whose population changes blocks of this one.
- A chunk that stays absent (assumed loaded) is never skipped: per-cell reads as before.

Decision: no setting (the lossless-core convention of docs/SERVER_PERF.md).

Measured (aws, 3 interleaved rounds, perf-probe + perf-layer, cb424b19 vs fc50e353): busy mean +1.4 % (median ms 1.584 ->
1.543), tnt mean +2.0 % (p95 +2.1 %). Below the survey's +3..5 %: the probe's `busy` has 276 entities here.
