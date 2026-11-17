# far-fix-b: far ring freshness (audit items 4, 5, 8, 10)

- **Recheck by region (4).** The per-chunk recheck (32 chunks / 100 ticks) is gone. Every `REGION_EVERY` (40) ticks one region header of the ring
  is read on a reader thread (`saved_in_region`); the tick thread compares its times with `sent` and queues the changed chunks (nearest first,
  `refresh`), which are read again under the same MAX_AHEAD limit as first reads. A pass over about 36 regions takes about 24 s of ticks at
  RD 80 (36 x 40 ticks = 72 s at 20 TPS is the upper bound with all 36 regions). Regions are visited nearest first, and a new pass starts at
  the nearest again. Not done: prioritising regions the server saved recently (the server's save loop is not hooked).
- **Demoted chunks (5).** `FarState::demoted_at` holds the wall second of the demotion (`sent` still holds the `DEMOTED` sentinel). A region
  header time later than it queues a read with `known = DEMOTED`. After the resend the chunk is an ordinary far chunk. The autosave of a
  still-loaded dirty chunk after the demotion causes one harmless resend.
- **Stored position (8).** `FarReader::read` returns Absent when the loaded chunk carries another position than (cx, cz).
- **Panics (10).** A panicking read is counted (`FarStats.panics`), printed once with `eprintln!`, and its (folder, cx, cz) is skipped by every
  reader for the rest of the session (a set in the pool, shared by all players).
- Per-tick cost: one integer compare per tick, one job per 40 ticks; the bench branch `far-bench` was not merged (its `heap_bytes` names the
  removed `recheck` field).
