# far-fix-a: far ring bookkeeping (audit slice A)

- Ring centre = the chunk map's tracked chunk (audit 1). `far_tick` no longer takes x/z.
- Stale unloads (audit 2): step 1 filters the queue to keys beyond max(ring, view); step 2 re-checks each key (in `sent`, in `ready`, or
  within the ring/view: skipped). A key that is only `inflight` is not a reason to skip (it may be outside the ring).
- Tickets (audit 3): `Net.far_ticket` counter, assigned lazily at the first read of a state. The pool keeps a `live` ticket set; `release`
  (reset, disconnect, respawn removal) drops queued jobs and finished results, and a job running at that moment delivers into nothing.
  The 30 s age pruning is gone (a result waits for its owner; a dead owner's results are removed by `release`).
- Late results (audit 6): a first read is dropped when `sent` already has the key; a recheck is dropped when `sent[key]` is not the
  `known` value (covers DEMOTED).
- Same-dimension respawn (audit 7): `far_reset` keeps `sent`, `demoted`, `unload` when the player's dimension equals `FarLink.dim_seen`
  (the dimension of the last reset); a dimension change clears all. Join counts as "other" only when the dimension is not 0, which is
  harmless (nothing is held yet).
- Unpopulated skip (user 2026-11-16): done in `run_job` (far_ring.rs), not `mc-core/far_read.rs`, so slice B can edit far_read freely. The
  chunk becomes `Outcome::Absent` (counted in `absent`, retried after ABSENT_RETRY_TICKS).
- Existing test `a_chunk_the_save_lacks_is_skipped_and_nothing_is_generated` now counts only populated chunks of the save.
- New tests are in `far_ring_fix_tests.rs` (a child module of `far_ring`, to see its private state); `far_ring_tests.rs` helpers became
  `pub(crate)` for it. The teleport test steps `far_tick` directly: a raw position edit makes the world stop ticking the player once its
  old chunk unloads (test artifact, vanilla behaviour).
- No COMPAT bump: no packet, id or world format change.
