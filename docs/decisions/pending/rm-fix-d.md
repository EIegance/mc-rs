# RM-FIX-D: agent robustness (audit rm-audit-1127, package D)

- L5 (user answer 2026-11-27): `ServerConfig.retry_crashed_hourly`, default true, `server.config.set` key, Host-tab checkbox "Retry crashed server hourly".
  The retry runs only after a crash-loop stop or a start that could not begin; NOT when "Restart after a crash" is off (the user wants it down) and
  never for a stopped server. One retry = a normal start with a fresh crash history (so it gets the usual backoff tries, up to 5 crashes).
  With the switch off the check re-arms every period, so switching it on later is enough. `Timing::crash_retry` (1 h; tests shorten it).
- M4: status events use the new `ConnHandle::try_event` (mc-remote conn.rs, +1 fn): a peer with a full queue misses the event; hello / server.status re-sync it.
  No agent-level stalled-peer test (a client cannot stop reading below the Noise layer); `try_event` is unit-tested in conn.rs, the broadcast in tests/robust.rs.
- L2: refused at start (console line, status `crashed` like any start that cannot begin): extra_args `--world --files --jar --upgrade-world --art-scan`
  (also `--flag=value`), and a `level-name` failing `valid_world_folder`. `--preset` / `--range` are not path flags.
- L3: the daily sweep (and once at agent start) deletes `*.mcpart` under `servers/` + `backups/` and any file in `state/incoming/` with mtime older than 7 days.
  `server.log` > 64 MiB is renamed to `server.log.1` at the next server start (an older .1 is replaced).
- L4: `last_unix` more than a day ahead of the clock is reset to now (the next slot backs up, no immediate backup); zips stamped more than a day ahead
  count as the oldest in retention (`apply_retention_at`).
- M2: `check_space(backups, size of the world)` before `save-off`, console line "not enough free space for a backup of '<world>'".
- No COMPAT bump: no game block / item / packet; the new config key is ignored by an older agent.
