## D-pending: Server manager app (PT2)

**What.** New crate `crates/server-manager` (binary `mc-server-manager.exe`), egui / eframe 0.36 like the launcher. Portable: profiles in
`<app dir>/servers/<name>/` (full 1.6.4 server folders + `manager.json`), backups in `<app dir>/backups/<name>/`. `mc_serve` is run
with the profile folder as its working directory (so `server.properties`, the lists and `level-name` resolve there), `--host` from the
profile (default `0.0.0.0`: the manager exists for hosting), `--jar` when `vendor-private/1.6.4/client.jar` is found, `MC_PERF_LAYER=0`
when the profile's performance layer is off. Modules: `props` (line-preserving Java-properties editor + key table), `profiles`
(import), `console` (process, stdin, roster from the log), `lists`, `worlds` (zip backup / restore), `launch`, `ui_*`.

**Decisions.**
- `server.properties` is edited line by line (ISO-8859-1 bytes, `\uXXXX` / `\:` escapes like `Properties.store`): untouched lines,
  comments, order, CRLF and unknown keys survive. The server rewrites the file itself (defaults added at start, `whitelist on`), so the
  editor re-reads it every 2 s while nothing is being edited.
- Import: world = `level-name` folder, else the one folder with `level.dat` (warned); the lock file, jars, scripts, plugins and other
  world folders are skipped and listed; `online-mode=true` is set to false in the copy (mc_serve refuses to start otherwise; no auth code is
  touched). The source is never modified; a failed copy removes the new profile. Copies run on a worker thread.
- Players: the roster follows `NAME [addr] logged in` / `left the game` / `lost connection` / `Disconnecting NAME:` and the answer
  to `list`. While the server runs, list edits go through its commands (it owns the files); stopped, only ops / white list are edited in the
  file (a ban line has a date, source, expiry and reason: bans are added through `ban`).
- Backup of a running server: `save-off`, `save-all`, 4 s, zip, `save-on`. Restore needs the server stopped and keeps a same-named world as
  `<name>.before-restore-<time>`. Stop = `stop` on stdin, killed after 90 s; closing the window stops all servers first.
- PT3's keys (spawn light level, world spawn) do not exist in the settings code yet, so they are not in the key table: they show up under
  "Other keys" when they are in the file and can be added by hand. Add them to `props::KEYS` once PT3 lands.

**Alternatives.** Re-using the launcher's `Running` (no timeouts, no roster, 5000-line log) - rewritten for the manager; talking to the
server by RCON or the query port instead of stdin / the log (needs a password and ports; stdin works with every profile); writing
`server.properties` through `mc_server::properties` (it drops comments and reorders keys in Java hash order).

**Evidence.** 23 unit tests (props round trip and escapes, a fake 1.6.4 server folder -> profile, refusals, world import, lists, zip
backup / restore, process plumbing with a stub child: spawn, command echo, clean stop, kill on timeout; roster; argument line); the
live test `live_tests` imports a server folder, starts the real `mc_serve.exe`, runs `op` / `say` / `save-all` / `list`, stops it
(exit 0, `ops.txt` and the world saved in the profile folder). Screenshots of all six tabs checked (`MC_MANAGER_SHOT`,
`MC_MANAGER_TAB`, `MC_MANAGER_AUTOSTART` are test hooks). Packaging: `package_personal.py` and `package_friend.py` build and include the exe.
