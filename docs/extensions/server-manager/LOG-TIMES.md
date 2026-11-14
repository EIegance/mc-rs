# LOG-TIMES: time stamps on server logs

User request 2026-11-13: "time stamps on server logs, and an easy way to view them without cluttering the logs view on the server manager".

## Decisions (the user's)
- Every server log line carries the time it was logged, taken when the line is logged (not when the manager reads it).
- The log file gets the full local date and time, vanilla 1.6.4's `FileLogger` format: `2026-11-13 16:24:05 [INFO] message`
  (`reference/src/server/net/minecraft/util/FileLogger.java`: `yyyy-MM-dd HH:mm:ss`, then ` [LEVEL] `, then the message).
- Server Manager log view: times hidden by default; hovering a line shows its time in a tooltip; a small clock button shows or hides a
  dim `HH:MM:SS` column for all lines; the state is remembered per user.
- A line from an older server (no stamp) gets the receive time, marked approximate in the tooltip (and `~` in the column).

## What it does
- Server (`mc_serve`), setting `server-log-times` (Server page, default ON, restart): every line the server prints goes through
  `mc_server::slog!` (was `eprintln!`, `crates/mc-server/src/serverlog.rs`). On: the line is `yyyy-MM-dd HH:mm:ss [INFO|WARNING|SEVERE] message`
  on stderr (vanilla's console handler uses the same formatter, so the console is stamped too) and is appended to `server.log` next to
  `server.properties` (vanilla's file handler appends). Off: the plain message on stderr, no file: exactly what it was.
- The format and its strict parser are `mc_settings::logtime` (shared by server and manager). The manager reads the prefix with
  `parse_prefix`: digits and separators exactly as written, one of three level words, nothing looser. A line that merely contains a date
  is not a stamped line. No structured side channel is needed: the server always writes the prefix at the start of the line.
- Manager (`console.rs`, `log_view.rs`): the prefix is removed from the shown text and kept as `Line.time` (`approx: false`). A line without it
  (older server, stack trace, panic output) gets the receive time, `approx: true`. The manager's own lines (typed commands, "server stopped")
  are exact. The server's level (WARNING / SEVERE) can raise a line's colour; the text rules of `classify` are unchanged.
- The clock button is in the console's "Quick" row. State: `console-view.json` in the manager's folder (per user, not per server).

## Notes
- Local time: Windows `GetTimeZoneInformation`, Unix `localtime_r`; the offset at the moment of the line.
- Levels are read from the text (`serverlog::level_of`), since the call sites were plain `eprintln!`s.
- Not stamped: the CLI modes of `mc_serve` that print results with `println!` (`--art-scan`, `--upgrade-world`), the Rust panic hook's own output
  (the manager marks those approximate), and everything before `server.properties` is read.
- Single-player switch: none; the integrated server has no console or `server.log`.
