# server-harden-1122 (fixes of `U:/mcwt/reports/server-robustness-audit-1122.md`, all 7 rows)

All limits sit behind the existing `server-hardening` switch (default on, SP switch as before) except row 7 (transport, like the 64 MB cap it lowers).
No new setting, no packet or format change (no COMPAT bump).

| # | Fix | Decisions |
|---|-----|-----------|
| 1 | `vox_patrol_edit`: one edit per sender per `VOX_EDIT_GAP` (5) ticks, own tick field (`vox_patrol_tick`, so a patrol edit never blocks a village edit); refused edits (non-King, too far) answer the sender only (`vox_answer_guards`) | a rate-limited edit is dropped silently, like `vox_edit` |
| 2 | `GroupJoin` joins the `VOICE_GAP` (20 ticks) gate | shares the tick with state / create / leave, as those do |
| 3 | `Begin` and `ListMine`: one each per `ART_START_GAP` (10) ticks per player, separate fields. `ArtStore` keeps totals (`usage`, `total_bytes`) built by one pass and dropped on any change of the rows (`rows_mut()`), not incremental sums | a refused `Begin` is answered `Busy` (the client waits for a Result; "server busy, try again"), a refused `ListMine` is dropped. Cache-invalidation instead of running sums: cannot drift from the rows |
| 4 | per address (`ART_PARTIALS_PER_IP` = 3) and an operator reserve (`ART_PARTIALS_OP_RESERVE` = 4 of the 32 slots); address unknown (integrated server) = no per-address cap | audit proposed 2 per address, 3 chosen (two players behind one NAT uploading together, plus a retry). **Not done:** dropping a partial when its connection leaves: resume over a reconnect is a documented feature (`PARTIAL_TTL_TICKS`, 5 min), the per-address cap bounds the memory instead |
| 5 | Proto2: a REGISTER of an already registered channel is taken once per `DEEP_TOGGLE_GAP` (the first one at join is free and does not delay the join's toggle); an echo of bounds that are active already is ignored | |
| 6 | first 8 REGISTERs per connection read (`MAX_REGISTERS`), each reduced once to <= 64 distinct names of <= 64 bytes (`hardening::canonical_register`) before the ~20 handlers scan it | a client listing more than 64 channels loses the later ones (the Rust client lists about 25) |
| 7 | `MAX_TICK_ANSWER_OUTBOX` = 8 MB of non-chunk packets (ids other than 51, 56) per outbox fill, overflow kick as before; chunk bursts keep 64 MB | counter resets whenever the outbox is found empty (end-of-tick write or mid-tick flush) |

Tests: `tests/vox_net.rs` (#1, #6), `voice_net.rs` (#2), `art_net/tests.rs` (#3, #4), `art_store.rs` (#3 totals), `proto2_net/tests.rs` (#5), `hardening.rs` (#6 list, #7).
