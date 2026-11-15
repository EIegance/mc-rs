# NIO-2: threaded transport (builder notes, 2026-11-14)

Spec: `net-io-off-tick.md`. Code: `crates/mc-server/src/netio/threaded.rs`, `netio/mod.rs` (`IoMode`, `poll_threaded`, `service_threaded`, `th_flush`),
`netio/codec.rs` (`Control::SetPhase`, `ping_wait`), tests `tests/netio_threaded.rs`.

Decisions (the spec did not settle them):
- **No setting in NIO-2.** The mode is `IoMode`; `Listener::bind` takes it from `MC_NETIO=threaded` (default Inline), `bind_with` takes it explicitly.
  `network-io-threads` (server + SP rows, default ON per the user) and the `lan.rs` / `mc_serve` wiring stay NIO-3. `mc_serve` already calls
  `Listener::shutdown(300 ms)` after its close polls (no-op inline).
- **Threads of a connection are spawned by the tick at intake** (not by the accept thread): the accept thread only accepts, applies the pending caps
  and queues the socket, so `updates` / the key never need sharing; accept order = list order is kept.
- **Gates are answered per queue item**: the reader marks an item `gate` when the codec stopped after it; the tick answers every gate item once
  (`Resume` / `Stop`). A login-phase `Unparsed` the tick meets after the login finished is stale (the codec ran ahead): ignored, the reader resumes in
  Play. `Control::SetPhase` moves the reader's phase at login without touching a gate.
- **Audit #6**: pending logins <= 64 in all and 4 per address (a connection counts until it logs in or goes); loopback is exempt unless
  `limit_loopback` (same rule as `max_connections_per_ip`); `Listener::throttle_ms` (0 = off, no setting yet) refuses a reconnect of a non-loopback
  address inside the window with "Connection throttled! Please wait before reconnecting.". The per-address connection limit stays on the tick at intake.
- **Writer** takes at most 256 KB of its channel per pass (otherwise the CFB8 of a backlog the tick keeps adding to starved the pass and its 2 MB
  overflow check: found by the never-reads test).
- Drain cap 4096 events per connection per poll; a terminal event (EOF / IO error / 30 s timeout) is only applied at the head of a drain (rule T1).
- Kernel buffers: a threaded reader reads 64 KB per call, not 8 KB.

Not done / for NIO-3..5: setting + wiring in `lan.rs`; NIO-4 voice off the tick; the bench gate table (a bench test exists:
`bench_tick_thread_instructions_inline_vs_threaded`, `MC_NETIO_BENCH=1`, needs the PMU VM `oracle`).
