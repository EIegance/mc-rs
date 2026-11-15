# NIO-3 + NIO-5: `network-io-threads` and the bench gate (builder notes, 2026-11-14)

Spec: `net-io-off-tick.md`; NIO-2 notes: `nio2-threaded-transport.md`. User 2026-11-13: default ON.

Decisions (the spec did not settle them):
- **Row**: `network_io_threads` (client key, `rust-extensions.txt`) / `network-io-threads` (`server.properties`), one registry row, `Integrated`, default `on`,
  `NextWorld`. Not live: the listener (and its threads) is made when the server binds / the world is opened to LAN, and a transport switch under
  connected players is not worth the risk. Page: the registry's Mobs page (it has the room: 12 of 12) shown in the Server Manager's **Server** category
  (`prop_tree.rs::explicit`), in the game under World > Simulation (the Server UI page is dedicated-only, so an SP row cannot sit there).
- **Dedicated**: `mc_serve` binds with `IoMode::for_setting(s.network_io_threads)`. **Single-player (LAN)**: `ExtOptions.network_io_threads` ->
  `Net::network_io_threads` (setup closure at world open) -> `LanHost::publish` copies it before `get_port` opens the listener. Closing the LAN host
  now calls `Listener::shutdown(300 ms)` (no-op inline).
- **`MC_NETIO`** overrides the setting both ways (`threaded` / `inline`, any case; anything else leaves it to the setting). `Listener::bind` (tests, goldens,
  parity) stays Inline unless `MC_NETIO=threaded`; the core's `Net::network_io_threads` default is false.
- Bad value in `server.properties` = Java `parseBoolean` (false), like every other bool key; absent = on, never written to the file.
- **Bench (NIO-5)**: `stress.py --netio [--netio-bots 1,8,100] [--rounds N]` runs the netio_threaded bench test on `oracle` (PMU) and writes a "Net I/O"
  block to `docs/perf/STRESS-HISTORY.md`. "Tick" = poll + tick + poll of the bench loop (the part of the 50 ms the tick thread works), 15 s runs, view 8, warm
  chunks, fake clients of the test (login + flying packets + chat), not `mc_bot` (needs a jar + the oracle's session server rules; the fake clients are what NIO-2 used).
- COMPAT: not bumped (no packet or format change).

## NIO-5 result (oracle VM, PMU, view 8, warm chunks, A B A B x2, counted from the clients connect to their leaving; table in docs/perf/STRESS-HISTORY.md)
| bots | transport | user Ginsn | kernel Ginsn | worst tick ms | p99 tick ms |
|---|---|---|---|---|---|
| 1 | inline / threaded | 3.556 / 3.548 (-0.2 %) | 0.304 / 0.185 (-38.9 %) | 8.8 / 8.3 | 6.4 / 6.0 |
| 8 | inline / threaded | 8.770 / 8.702 (-0.8 %) | 0.536 / 0.358 (-33.2 %) | 25.9 / 21.8 (-15.8 %) | 22.5 / 19.7 (-12.6 %) |
| 100 | inline / threaded | 44.01 / 44.13 (+0.3 %) | 3.108 / 3.663 (+17.9 %) | 204.8 / 107.2 (-47.7 %) | 143.8 / 96.9 (-32.7 %) |

Reading: tick-thread user instructions do not drop (the tick own work, chunk packets and compression, dominates; the spec 15 % estimate did not
materialise); kernel time drops 33-39 % at 1-8 bots but RISES 18 % at 100 (the tick wakes many writer threads); the gain is the tail: worst tick -48 %
and p99 -33 % at 100 bots. Not slower at 1 bot. Open: batch the writer wake-ups per poll to cut the 100-bot kernel time.
