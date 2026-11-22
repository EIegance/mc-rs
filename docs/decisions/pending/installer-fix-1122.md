# installer-fix-1122 (audit U:/mcwt/reports/installer-audit-1122.md)

Fixed: #1-#11 except where noted. Decisions where the audit left a choice:

- #1 Setup writes a provisional `install-info.json` (`"partial": true`) before the first file. `folders::is_failed_first_install` also accepts
  folders an OLD setup left (only `.staging`, or record-listed program files + bookkeeping files + an empty / first-start `data`); anything
  else stays "foreign". The uninstaller treats such a folder as the setup's too. No "Remove what was installed" button on the Failed page
  (the uninstall path and a re-run of setup cover it); a cancel keeps `.staging` for the resume.
- #2 A failed or cancelled swap moves the laid-out files back into `.staging/blobs/<sha>`; leftover `.staging/files` of a crashed run is
  re-staged before the space check. The swap rollback returns new files to `.staging/files` instead of deleting them.
- #3 Journal `.staging/swap-journal.jsonl` (written + flushed before each rename). Recovery rolls BACK (not forward), at launcher / client
  start (`cleanup_old`) and at the next swap; skipped while the update lock is held. `cleanup_old` also scans sub-folders (exe/dll only,
  depth 6, never `data/`, `.staging`, `update-staging`, links).
- #5 `update_source` goes into the first `launcher.json` only for a web install from a non-default host. The import still replaces that file
  (`portable_import::is_initial_launcher_json`), so an imported old `launcher.json` drops the source (accepted). Engine default port is now 25580.
- #7 Engine: a record write that fails after the swap is `Report::record_error` (success + warning in the launcher). NOT done: re-writing
  the record at the next start without the manifest in memory (the Check-now repair writes it); `needs_admin` only on PermissionDenied/NotFound.
- #9 Manifest gets `min_reader` (default 1, omitted when 1); a reader refuses only `min_reader > FORMAT`. Already deployed builds still
  reject `format != 1`, so the first format bump still needs setup.exe for them.
- #6 Helper watches the new launcher 4x STARTED_WAIT (60 s), rolls back if it exits, deletes `.old` itself when it stays up.
- #11 Republish: old folder renamed to `.old-<name>`, new one renamed in, old deleted; old restored when the rename fails.
- #4, #8, #10 as in the audit.
