# LOG-TIMES decisions (builder, 2026-11-13)
- The Rust server wrote no `server.log` at all (everything went to stderr); with the extension on it now appends one, vanilla format. Off: no file, as before.
- Vanilla's console handler uses the same formatter, so the console lines are stamped too (the user said the console stays as is only if vanilla's has no stamp). The manager strips the prefix from the shown text.
- Setting `server-log-times`, Server page, default ON, Restart (the format of the log counts as behaviour). No single-player row: the integrated server has no log file.
- Levels (INFO / WARNING / SEVERE) come from the message text (`serverlog::level_of`), not from the call sites; a rough heuristic, only used for the prefix and a colour hint.
- Time zone offset is the current one (Windows: `GetTimeZoneInformation`), as the lines are at most seconds old.
- Not stamped: `println!` CLI modes, panic hook output, lines before server.properties is read. The hover tooltip also works while the column is on.
- No COMPAT bump (no block / item / packet / world change).
