# update-safety (slice B of the 2026-11-16 update audit)

Decisions made where the audit left room (spec: U:/mcwt/reports/update-audit-1116.md, findings 2-5, 7, 9-13):

- **Update lock**: `.staging/update.lock`. Windows: opened with share mode 0 (a second open fails, the OS frees it when the process dies, so no stale
  lock). Other platforms: `create_new`, stale after 6 h. Taken by `update_with` (so every caller: launcher, elevated step, setup web install).
- **In-use re-check**: `suite_update::update_guarded(.., in_use)`; `update()` keeps its signature (`|_| false`). The check runs twice: after the
  download (blobs stay staged for the retry) and right before the swap. The app list (`APPS`, `running_apps`) moved into mc-update; the launcher
  re-exports it.
- **Close during an update**: refused (CancelClose) while an update installs; the launcher closes by itself when it is done (a line on the Play
  page says so). Not blocked while `Restarting` (the helper waits for the exit).
- **Self-update rollback**: the new launcher writes `.staging/launcher-started.ok` on its first frame; the helper waits 15 s. Not running and no
  marker = crashed: roll back and restart the old one. Running but no marker = slow: kept (it deletes `.old` itself). A downgrade to a launcher
  older than this change never writes the marker and would be rolled back after 15 s (accepted: the helper copy is the NEW code).
- **Staged launcher retry at start**: at most 2 tries (`self-update-tries`, reset by the marker), then left alone; the check shows the update.
  "Up to date" now also requires the running launcher file to be the manifest's, so a rolled-back launcher shows as an update.
- **Finding 12**: a full "Check now" that hides server-bundle files offers "Restore the suite's version" (Program Files installs: the elevated step
  sees an up-to-date check and does nothing; not handled).
- **Finding 7**: `install::older_question`; `Options.allow_older`; the elevated second start gets `--older-ok`. `install()` refuses without it.
- **Finding 9**: the suite carries `updates/<name>.mcu` (one level), nothing else of `updates/`.
- **Finding 2**: `package_personal.py` exits 2 before the build when the legacy sound folder is empty or backport files are missing or changed
  (`--allow-missing-assets` for a throw-away build). The Server Manager's "removes N files" confirm on Publish is NOT done.
- **Finding 11**: free-space check (download + 10 %, minus what is staged) in the suite engine (Windows only: `GetDiskFreeSpaceExW`; unknown = no
  check). The bundle path (`job.rs`, 2x size, delete `update-download` on Cancel) is slice A's file and is left.
- No `mc_update::COMPAT` bump: no packet, block, item or world change; the install record format is unchanged.
- The Windows-only code (update lock, `free_space`) is not compiled by the Linux VM jobs; it follows the shape of `sysutil.rs` / `worldgen_upgrade.rs`.
