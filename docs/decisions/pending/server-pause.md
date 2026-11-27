# SERVER-PAUSE (pause-when-empty-seconds), decisions

- Key `pause-when-empty-seconds` (Server page, dedicated only, default 300 = on, Restart, 0 = off). Off runs the old loop (one extra `enabled()` check).
- The count starts at server start; after a wake by a console command (not a login) it starts again from the wake. `save_for_pause` is `save-all` but respects `save-off`
  (a backup that is copying must not see files change): then only the players are written.
- Paused loop (`pause_empty::wait_paused`): poll listener, query, rcon; run world-free console lines (list, help, save-all/on/off, stop, say, op, deop, ban*, pardon*, whitelist,
  kick, banlist) without waking; any other line wakes the server and is queued as before. `stop` while paused ticks once, then stops as always.
- Rcon commands run against the frozen world as they arrive (they do not wake the server); with query or rcon on, the wait is capped at 100 ms (10 wakeups/s).
- No single-player switch: the integrated server always has its local player in `Net::players` (it already pauses with the game menu); Open to LAN does not change that.
- Wake sources: the threaded transport's doorbell (a connection or a packet), and the console thread rings it per line; the inline transport (`network-io-threads` off) polls every
  100 ms. A stop signal only sets a flag, so it is noticed within the 1 s idle cap.
- World Studio admin socket: a paused server wakes when a Studio client connects and does not pause while one is connected; its accept loop backs off 15 ms to 240 ms.
- Manager: `mc_host::Console::paused` from the lines `[pause] paused` / `[pause] resumed`; the header shows "Paused (no players)" (remote servers too: their console lines come
  through the agent). Backups: the agent's "played" rule counts `joined the game` lines and online players, both unchanged; a backup of a paused server runs `save-off` /
  `save-all` / `save-on`, which run paused without waking it.
- mc-agent idle loops: supervisor 50 ms tick -> 500 ms while a server runs steadily (its output wakes the thread anyway), status thread 100 -> 500 ms, backup thread parks 1 s
  (unparked at shutdown), main loop 200 -> 500 ms.
- Not changed: the voice UDP relay, the LOD service and the far ring are idle without players (far ring waits 500 ms, the connection sweeper 500 ms).

## Measurement
Linux VM (ovh, loaded), empty `mc_serve`, 120 s window after the pause settled; env-gated tests `MC_IDLE_MEASURE=120` (`tests/pause_empty.rs`, `mc-agent/tests/idle_cost.rs`):
- mc_serve before (pause off, the old loop: 1 ms socket polling): cpu 1.89 s / 120 s (4.7 s per 5 min), 930 wakeups/s.
- mc_serve after (paused): cpu 0.01 s / 120 s (0.03 s per 5 min), 3.0 wakeups/s (the connection sweeper 2/s, the main loop 1/s).
- mc-agent with one running idle server, before: cpu 0.27 s / 120 s, 90 wakeups/s (acceptor 50/s, supervisor 20/s, backup 10/s, status 10/s).
  after: cpu 0.04 s / 120 s, 10.5 wakeups/s (acceptor 5/s backoff 20-200 ms in mc-remote, status 2, supervisor 2, backup 1, policy 0.5).
- docs/ref/SETTINGS.md: the generator fails on `.ext()` (settings-audit F3, FP-C not landed), so the row was added by hand; regenerate once FP-C lands.
