# Save audit fixes 1-6 (2026-11-11)

- **Signals (1):** no new dependency: `signal` / `SetConsoleCtrlHandler` declared directly (`mc-server/src/shutdown_signal.rs`). The
  handler sets a flag, `mc_serve`'s loop turns it into `stop_requested` (the normal `/stop` save). A second signal exits at once (130).
  A Windows close / logoff / shutdown event holds the handler up to 20 s until the save is done.
- **Client exit (2):** `client/src/exit_save.rs` keeps the integrated server's pipe; Vulkan errors and `client_panicked` call
  `stop_and_wait(20 s)` (best effort, the exit never hangs longer).
- **session.lock (3):** vanilla semantics (`AlphaWorldStorage`): the start time is the file's content, the newest process wins, the old
  one skips `Host::save_worlds`, and refuses region / player / level.dat writes (`session_lock::guard_file`). Opening a world whose lock
  is fresh does NOT refuse: it takes over and prints a warning (decision: the audit suggested refusing; vanilla takes over).
  `touch_session_lock` now only refreshes the mtime (it used to rewrite the content, which would have stolen the lock back).
  A missing / short / unreadable lock file is not treated as a loss (no data-loss from an antivirus sharing violation).
- **Oversize chunks (4):** vanilla drops them silently. Ours: zlib bytes go to `region/c.X.Z.mcc`, the region slot holds a one-sector
  stub with compression byte 0x82 (older builds read it as an absent chunk, as before). Read in `RegionStorage::read`; LOD / blend /
  tool readers that call `RegionFile::chunk_stream` directly still see such a chunk as absent (not done). COMPAT not bumped: no client
  needs it to join a server.
- **Atomic writes (5, 6):** `mc_core::atomic_io::write_atomic` (tmp + sync + rename + dir fsync on Unix) for level.dat / level.dat_old,
  players, villages, scoreboard, maps, idcounts, ops / white-list / bans, server.properties, options.txt, world rename. A
  player file that fails to decode is copied to `NAME.dat.corrupt` before the next save replaces it.
- Commits 3-6 are one commit (the changes share storage.rs / host.rs).
