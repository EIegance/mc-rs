# SAVE-FIX A+B+C (+ SERVER-LONGRUN P2), 2026-11-27

Spec: save-safety-audit-1127.md (F1-F5, F7, F8, F9, F10, packages A-C). Data-safety fixes in core, no settings (they change no gameplay).

## Differs from vanilla 1.6.4 (all data-loss fixes)
- F1: an unreadable oversize-chunk side file `.mcc` (not "not found") panics like an unreadable region file (server stops, file untouched). Vanilla has no side files.
- F2: an undecodable chunk is copied to `region/corrupt/c.X.Z-<unix secs>.bin` (once per chunk per session) before it is regenerated (the regeneration is vanilla's).
  An undecodable side file is renamed `.corrupt`.
- F3: a dead File IO Thread no longer stops the crash save: `flush()` / `World::save_all_chunks()` drain the queue inline (the killer chunk is logged and
  skipped), write every dirty region, return Err("the File IO Thread failed: ..."), and the storage is inline afterwards. `write_world` runs each step in its
  own catch_unwind. A chunk whose NBT does not encode (string > 64 KB) and a region that refuses a chunk are logged and skipped instead of a panic (vanilla's
  `saveChunk` catch).
- F5: `session_lock::heartbeat` (touch every 20 s) from `Host::after_tick` and the integrated paused path; only for a world this process owns.
- F8 + SERVER-LONGRUN P2 (one mechanism): clean regions are closed LRU past 32 open / 256 MiB at each region open, and clean ones idle 5 min at each
  flush; dirty regions only by the flush; 256 stays the hard ceiling. `flush_dirty` still writes whole files (user decision). The IO thread's flush error is
  returned by the next `autosave_chunks()` (now `-> Option<io::Error>`), the host logs it with slog.
- F9: save_writer keeps a failed job (unless a newer write of that file replaced it) and the next save re-queues it.
- F10: a player file that decodes with a wrong tag type starts the player fresh (was a panic at every login); `.corrupt` copies are `.corrupt.N`, never replaced.

## F4 (player sees failures)
`mc_core::save_health` (failed / ok / snapshot / all / clear / progress). Dedicated server: red chat to ops + log once a minute while failing
(`Net::tell_ops_save_trouble`). SP client: red chat line at once and every minute (`save_warning`); world-select asks before opening a world whose lock is
fresh ("Open anyway" / "Back"); Save and Quit shows a "The world could not be saved" screen when the final save left a failure.
- DECISION (deviation from the spec text): no interactive "Try again / Quit without saving". The server thread owns the world during shutdown and the
  client blocks on its stop, so a retry UI needs a pipe protocol. Instead `IntegratedServer::shutdown` retries the final save twice (1.5 s apart) when a failure
  started during the shutdown, and the screen reports what is still failing. Follow-up if wanted: a real retry screen.
- DECISION: heartbeat is not touched for worlds without a lock owner (tests) or whose lock another process took.

## F6 (done as part of B): `Saving the world: N/M region files` every 5 s from mc_serve while a flush runs (progress callback), so the agent's silence timer sees life.

## F7 client: hidden top-level window thread (`end_session.rs`) answers WM_QUERYENDSESSION (ShutdownBlockReasonCreate, `save_open_world`, answer TRUE) and
WM_ENDSESSION. Not verifiable here (no log-off test); the message handler body is unit-tested.

## Open
- Pause When Empty (branch worktree-agent-a0a4434a6e2bde92c) has not landed: its `wait_paused` loop (or `Host::save_for_pause` caller) must call `host.heartbeat()` (pub, cheap).
- No COMPAT bump (no packet / block / world-format change; `region/corrupt/` is a new side folder only).
