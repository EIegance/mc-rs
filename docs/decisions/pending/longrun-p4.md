# LONGRUN-P4 (server long-run audit, package P4)

- `mc_serve` console reader is `console_lines(BufRead, tx, bell)`: lines are read as bytes and converted lossy (U+FFFD), trimmed as before.
  Only EOF, a closed receiver or a non-Interrupted I/O error ends it (the last one so a dead pipe cannot spin; the audit text says "only EOF": a
  persistent error would loop forever, so it counts as the end). `Interrupted` is retried, the partial line is kept.
- rcon `save-all` while paused: `wait_paused` calls `Host::write_requested_save()` after the socket poll (`extra`), so the save is written at once and
  the server stays paused. Same code as the paused console `save-all` (`run_paused_command` now uses it). `host.rs` got that one small method.
- Heartbeat (session.lock every 20 s while paused): see the commit message / report for whether SAVE-FIX had landed.
