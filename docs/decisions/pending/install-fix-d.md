# INSTALL-FIX-D: bundle swap under the update lock (audit 2026-11-27 #9)

- `apply_staged` now takes `UpdateLock::acquire(install)` before verifying and swapping. Busy -> `UpdateError::Refused` ("another update of
  this folder is already running"); the pointer (`pending`) and the staging folder are kept and the install is not touched.
- Inside the lock it calls `recover_unlocked` instead of `recover_journal`: `recover_journal` takes the same lock itself, so calling it
  while holding the lock would find the lock busy (same process) and silently skip the undo.
- The lock file is `install/.staging/update.lock`; the bundle staging folder is `update-staging` (bundle.rs), so the final
  `remove_dir_all(staging)` never tries to delete a locked file. If a caller ever passes `install/.staging` as the staging folder, that
  assumption breaks: revisit then.
- Verify now runs after the lock is taken (order only matters for the busy case, where nothing is touched either way).
- Not changed: `apply_staged_checked` (its stale-bundle discard still runs before the lock; a busy lock returns Refused from
  `apply_staged` without discarding anything).
