# lodsvc-audit-fixes (audit lod-service-audit-1124, M1-M5 + S1 S2 S7)

- Reads and finished answers are keyed by the connection id (`PlayerEntry::conn`, kept over a respawn), not the entity id (M1).
- A player's reads are a list (`pending`: node, version the client had, tick, stale flag) instead of a counter. Finished reads are claimed every tick
  whatever the brake says; a read older than 60 s (1200 ticks) is given up and its late answer dropped (M2, also covers a job lost to a pool panic).
- The outbox is capped per player: 2 MB (40 ticks of the send budget) or 4096 answers; above it `pick_reads` gives room 0, so nodes stay in the queue
  (back-pressure, nothing dropped; the queue itself is still capped at MAX_QUEUE as before) (M3).
- Held-at-read-submit (audit M5 suggestion) was NOT used: it would send a Dirty before the stale answer, which the client would then keep. Instead a
  change routed to a node whose read is under way marks that read stale (its answer is dropped and the node read again with the client's version), and
  one whose answer waits in the outbox pulls it out and queues the node again (have 0). `any_held` now means "held, pending or outbox non-empty" so
  changes are not dropped while a player has reads pending (M5).
- M4: `flush_pyramid` takes the commit lock before the keys, so a forced flush (the import's) waits for the live worker's rebuild. The "node_ready false
  while mips pending" part of the audit was not added: during live play keys are pending most of the time and it would stall every read; the lock
  order already makes the import mark a region ready only after its mips exist.
- S1: a re-ask keeps the tick of the first ask (WAIT_TICKS forced read can come). S2: a column whose section could not be read is sent with the version
  of what was sent (the client asks again). S7: a Want whose node edge is farther than distance + HELD_MARGIN (16) from the player's chunk of the last tick is
  dropped (needed `LodState::center`).
- Not done: S3-S6 (ingest commit error, fsync, background open, replan cancel), and the "regions outside the plan radius count as ready" half of S1.
- No wire change, COMPAT not bumped.
