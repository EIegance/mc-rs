# INST-3 decisions (launcher: Updates page, install rule, self-update, app buttons)
- Code: crates/launcher `suite_ctl.rs` (source, check, install rule, update), `self_update.rs` (helper swap), `suite_ui.rs` (Updates tab, Play-page banner + buttons).
  Setting `update_source` in launcher.json (default `minecraft.boak.website:25580`; no port = 25580; https refused).
- UI: new tab "Updates"; on the Play page a "Server Manager" / "World Studio" button row (disabled with a tooltip when the exe is not next to the launcher)
  and a "Version X is available" line. Not screenshot-checked.
- Check: on start and every 30 min while open (not in screenshot mode). The automatic check trusts the install record (record == host manifest = up to
  date, no hashing); "Check now" and a changed source compare every file (finds damaged files). A failed automatic check never hides an offered update.
- Not a suite install = no updates: a folder with `.git` or `Cargo.toml` next to the exe (a source checkout) or a build without the update key. Without an
  install record the update still works (portable zip, first adoption) but deletes nothing (INST-1 rule); an install whose files are exactly the host's
  suite gets the record at the check.
- Install rule: "apps running" = the exe of mc-client / mc-server-manager / mc-world-studio / mc_serve in THIS install cannot be opened for writing
  (Windows sharing violation, Linux ETXTBSY), so no process list and no name clashes with other installs. Update pressed while some run: the page names
  them and starts by itself once they are closed (Cancel leaves it). `run_update` re-checks the rule itself. The download starts only after that
  (INST-1's `update` is one call; no separate download-while-running phase).
- Self-update: the launcher passes its own exe path as `defer`, then copies itself to `.staging/launcher-updater.exe` and starts it with
  `--apply-self-update <install> <exe> <sha256>`, then closes. The helper checks the staged file against the signed sha, waits (60 s) until the old exe is
  writable, renames it to `.old`, moves the new one in, verifies, starts it, deletes `.old`. Any failure puts the old file back and starts it. A failed
  swap leaves the launcher staged and shows up as a file difference in the next check; no retry marker file.
- The install record is written right after the files are in (also when only the launcher stays staged).
- Play is blocked while an update installs. COMPAT not bumped (no game packet / block / world change). The `.mcu` path is untouched.
