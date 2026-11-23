# manager-fix-1122: server manager findings of manager-launcher-audit-1122 (H1, 3, 4, 7, 9-12, 15-18)

Launcher findings (2, 5, 6, 8, 13, 14) are the other builder's.

- **H1**: the question is stored with its profile (`confirm: (profile, Confirm)`) and `do_confirmed` works on that profile, never on
  the selection. It is an `egui::Modal` now (nothing behind it clickable); the text names the server. An import finishing never switches
  the view while it has unsaved edits (#7), so it cannot change a target either.
- **#3 close**: closing waits for running tasks too (status bar names the task; the window closes when servers and tasks are done). No
  "stay open" button: kill the process from the task manager if a task hangs. Restore extracts to `<profile>/.mgr-tmp-<world>-<stamp>/`
  and renames at the end; imports build `servers/.mgr-tmp-<name>/` and rename at the end. `.mgr-tmp-*` folders are never listed (profiles,
  worlds) and `servers/.mgr-tmp-*` is swept at the manager's start.
- **#4 single instance**: exclusive `std::fs::File::try_lock` on `<data dir>/manager.lock`. The second program writes
  `manager.focus` and exits; the first polls it every 0.7 s and un-minimises / focuses (no Win32 API needed; Windows may only flash the
  taskbar). Skipped for `MC_MANAGER_SHOT` and `MC_MANAGER_MULTI=1` (parallel screenshot scenes). Lock file cannot be made: runs unprotected.
- **#7 unsaved edits**: a click on another server with unsaved properties / extension edits asks Save and switch / Discard and switch /
  Stay (no per-server drafts: simpler, nothing silent).
- **#9/#17**: Delete server refuses (and runs as a task) while a world task of that profile runs; the Content tab is replaced by a notice
  while one runs. The pack operations themselves stay on the UI thread (small files); "Re-take blend frontier" too.
- **#10**: backup of a running server whose save was not confirmed in 120 s: the zip is written and reported in red as possibly inconsistent
  (not aborted: the user may still want the copy). A server that is gone (send fails) skips the 120 s wait.
- **#11**: no more automatic kill. After 90 s without a new console line during a stop the manager asks: Keep waiting / Kill it (a
  printing server never triggers it).
- **#12**: restore requires `<world>/level.dat` (or `.dat_old`) in the zip, before anything moves.
- **#15**: manager imports call `worlds::drop_identity` on the copied world (server and world import).
- **#16**: world sizes are measured on a background thread ("measuring ..." in the table); `tree_size` does not follow links/junctions.
- **#18**: extension `.properties` saved atomically.
- Off the UI thread now: delete world, delete server, size scan, import, restore, backup (as before). `Delete backup` (one file) stays.
