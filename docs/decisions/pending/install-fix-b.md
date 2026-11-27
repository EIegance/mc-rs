# INSTALL-FIX-B (audit 2026-11-27 findings #5, #7, #8)

- The exit notice covers the client only (title "Client ..."), not the Java server: a server that stops by itself exits 0, and a kill by the launcher
  (`Running::kill`) is never reported. Shown in the Play page's error line (the tab switches to Play).
- The cheap 30-minute check stats only the record-listed `.exe` / `.dll` files, not every file: a missing data file still waits for "Check now".
- One-window lock: `launcher.lock` + `launcher.focus` in the launcher's data dir (`run_dir()`), taken after `update_cli::startup` (child modes and the
  restart paths never reach it). Skipped for `MC_LAUNCHER_SHOTS` and a new `MC_LAUNCHER_MULTI` (test windows). No data dir (layout not found): no lock.
  The first window wakes twice a second to look for the focus request.
- Texts: the Java builds' "Missing ... build it with setup_reference.py" became "This build is not available in this folder ... Choose the Rust
  port". The spawn error names the program and hints at the antivirus for every game start, Java included.
- The launcher's own `run_native` Err uses A's `show_error_box` (OpenGL wording) and exits 1. No COMPAT bump (no packet / id / format change).
