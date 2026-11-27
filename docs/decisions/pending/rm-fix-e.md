# RM-FIX-E (audit rm-audit-1127, M5 + L6)

- M5: a host server name must pass `mc_host::profiles::valid_name` (the agent's own rule) to get a RemoteServer, mirror, console pump or
  cache folder. `HostLink::cache_dir` returns `Option`. A refused name is noted once per link on the status line ("not a plain name, so it
  is ignored"), then silently skipped. Backup rows with a name that is not a bare `*.zip` (no `/ \ : NUL`, no leading `..`) are not shown,
  so they never reach the save dialog or a request. The Manager does not depend on mc-agent at runtime, so the check is a small local fn.
- L6: `Remote::unpair` now returns `Result<(), String>`: it drops the host from the list and `hosts.json` at once; a worker thread
  asks the agent, closes the link and deletes `<data>/remote/<id>`. The "Unpaired from X" / "Removed X ... not reachable" text arrives as a
  status-line note through `Remote::poll`. Opening the Host page of the same host again is impossible meanwhile (it is out of the list).
