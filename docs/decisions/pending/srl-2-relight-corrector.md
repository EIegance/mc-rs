## D-pending (SUPERSEDED by p7-14-relight-v2-starlight.md, SRL2-1 removed the corrector): SRL-2 server relight corrector (`mc-core/src/world/relight_ext.rs`)

What: the P7-14 corrector behind `World.server_relight`. Suspect queue (insertion-ordered Vec + PosSet dedup) fed by T1 chunk
generated, T2 population (2x2), T3 chunk loaded from disk, T4 every vanilla bail-out (`update_light` outside the loaded 17-area,
its `< 17` Manhattan cut and its queue-full cases in both phases, `chunk_update_sky_light` / `chunk_light_gaps` outside a loaded
area), T5 a corrector write that created a section. `World::server_relight_drain` runs in `tick_server` after `tick_chunks`,
before `chunk_map_tick`: <= 8 scans and <= 2 re-seeds per tick and dimension. Scan = every cell of the chunk's sections (plus
the one above the highest of the 3x3) equals `relight::find` over a 3x3 window (the spec's lemma). Re-seed = cells back to their
sources, held light withdrawn (`Relighter` decrease queue, spills into loaded neighbours), sources + neighbours' border light flow.
Off: one bool check per hook site; nothing queued, no packets (SRL-3 does the resend).

Deviations from the spec text:
- T4 queues every loaded chunk within 16 blocks of the cell (up to 9), not only the chunk of (x, z): what the cut-off leaves
  stale lies in the neighbours (the 500-change test failed with origin-only).
- Guarantee is a loaded **5x5**, not 3x3: a chunk's value depends on its neighbours' stored light, and a ring chunk without its
  own 3x3 is never corrected. Test 1 asserts 0 wrong cells for every chunk with a loaded 5x5 vs `Dense::relight_all` of its 3x3
  (stored heights); 3x3-only chunks are corrected later, when the ring loads (its re-seed spills back).
- No "chunk modified flag": the port's `Chunk` has none (saving does not depend on it).
Evidence (aws, release): tests/server_relight.rs 7 tests (generated terrain 24357 vanilla-stale cells -> 0; scan clean <=> equal
on 40 random corruptions; 500 interleaved block changes + partial drains -> 0; only light changes, world Random untouched;
budgets; bail-out hooks; option off = counts (0,0)). Cost: clean scan 0.54 ms, re-seed 0.92 ms per chunk.
