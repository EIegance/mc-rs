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
(below)
