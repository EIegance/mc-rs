# RM-2 `mc-agent` core: decisions (builder, 2026-11-26)

Plan sections 1, 2, 3, 5, 7. Closest reading of the plan; change freely. No `mc-settings` row, `mc_update::COMPAT` not bumped (no game packet / id / format).

- **Contract for RM-5 (EVENT shapes).** `console.subscribe {server, since_seq?}`: header RES `more:true` = `{server, first_seq, next_seq, missed, reset, status}`
  (`reset`: the asked `since_seq` was beyond the ring, i.e. the agent restarted: the last 2 000 lines follow; `missed`: lines gone from the 20 000 ring),
  then EVENTs `{"t":"line","seq","text","level":"info|warn|error|echo|system","stamp":"2026-11-26 16:24:05","approx"}` and `{"t":"status",...}`; ends on CANCEL.
  Stream-0 status EVENTs `{"t":"status","server","status","pid","since","players","restart_in"}` go to every paired connection on each status change.
  `server.status` answers the same fields without `t`, plus `port`. `server.command` takes `{server, line}`. `server.config.set` merges `{auto_restart,
  start_at_boot, backup:{every_hours,at,keep,only_if_played}}` and answers the whole config (validated, error `bad_args` = a new code beside the plan's list).
  `pair.finish` answers `{agent_name, fingerprint, name}`; `pair.list` -> `{pcs:[{name,fingerprint,paired_unix,you}]}`; `pair.remove {name|"self"}` -> `{removed}`.
  `hello` caps in RM-2: `console multi_server` (RM-3 / RM-7 add theirs with `t.cap(..)` in their `register`).
- **ops.rs** is a table: `Table::op(name, fn(&Ctx, Request))`, `cap(..)`; RM-3 / RM-7 add `their_module::register(t)` at the marked comment lines and `pub mod` in lib.rs.
  `Ctx` gives paths, `Supervisor` (`sender(name)` for save-off/save-all/save-on, `server(name).joins()` for "somebody played"), the policy and the config.
- **`desired_running`** is set by start / restart, cleared by stop / kill; a crash and the SIGTERM shutdown keep it (so the next boot restarts the server).
- **Crash rules.** An exit nobody asked for is a crash (also exit 0). 5th crash within the window -> `crashed` (4 restarts). A start that cannot spawn (no
  `builds/current/mc_serve`) goes straight to `crashed` without backoff, with the reason in the console. Explicit Start / Restart forgets the history.
- **Stop silence rule** as the plan: the agent kills a stopping server only after `STOP_TIMEOUT` (90 s) without a console line; `server.kill` kills at once.
- **Pair code** is polled from `state/pair-code.json` (2 s) and the file is deleted when used / expired / burnt; the daemon never writes a code, only the CLI.
- **Install** copies itself to `bin/`, unpacks the appended signed `.mcl` (`--from FILE` names another carrier; a build without an embedded update key refuses
  a bundle), makes `server default` (game port 25565 or `--server-port`) when no server exists, writes the unit, `systemctl enable` + `restart`, `ufw allow`
  when ufw is active, prints code / addresses (`hostname -I`) / fingerprint. `--no-systemd` writes `<root>/mc-agent.service` and skips user, systemctl, ufw.
  A new server (`server.create`) takes the first free port from 25565. `uninstall --purge` asks for the host name first and refuses a folder without `state/` or `bin/`.
- **Deps.** Only `libc` (unix; already in the lock file) was added; SIGTERM / SIGINT use `libc::signal` with an atomic flag instead of `signal-hook`; cap-std is RM-3's.
- **Touched mc-host:** `ServerProcess::pid()` (one accessor). Not done here (RM-3): `fs.*`, `worlds.*`, `backup.*`, `agent.put_lang_jar`; (RM-7): `update.*`.
- **Unpair of the caller itself** (`pair.remove {name:"self"}` or its own name): answered first, the key is removed 300 ms later. mc-remote now checks "still paired" on every writer turn, so removing it first could close the session before the answer was written (flake found by the land gate: `Closed` instead of ok).
