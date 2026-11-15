# Manager / launcher / update audit 2026-11-15: fixes and choices

All 13 findings of `U:/mcwt/reports/manager-update-audit-1115.md` were re-checked against the code and fixed (none skipped).

Choices the audit left open:
- #10: `mc_serve` prints `[save-all] the world is written` after a console `save-all` has written the world (not after the 900-tick autosave).
  The Server Manager's backup waits for that line (120 s cap) instead of a fixed 4 s sleep. One extra console line, only on `save-all`.
- #6: `mc_serve --managed` (passed by the manager) treats stdin EOF as `stop`. Without the flag the vanilla behaviour stays (EOF ends the reader).
- #5: Stop / Restart / window close send `save-on` before `stop` (harmless when saving is on).
- #2: every world task of a profile (restore, upgrade, backup, copy) disables that profile's Start (and `start()` refuses); the art scan does not.
- #11: instead of a version bump, `apply_staged` records the files and hashes a server-offered bundle installed (`bundle-applied.txt` in the
  install folder). In "Check now" a same-version suite plan ignores a changed file that still has exactly that hash. The suite
  signature / hash / rollback logic is unchanged.
- #9: `mc_settings::file::write_atomic_bytes` (tmp + fsync + rename) for `profiles.json`, launcher settings, `manager.json`, `server.properties`;
  a `profiles.json` that does not parse is copied to `profiles.json.bad` before the (empty) store can be saved over it.
- #12: "Copy all" always prefixes each line with its full date and time (`~` for a receive time), whether the clock column is on or not.
- #13: setup refuses to install over an install whose `.exe` / `.dll` (other than the setup itself) is running, naming the files.
