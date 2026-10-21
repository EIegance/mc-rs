## D-pending: Test windows are background by default (D216, inverted; user complaint 2026-10-21)
**What.** Agent-started test windows grabbed the user's keyboard, mouse and focus. D216 made the Rust client a background test
window only for `--screenshot` / `--scene` / `--do` / `MC_REMOTE_PLAY` / `MC_NO_FOCUS=1`; every other start (a script that forgot
the variable, `cargo run`, an ad-hoc check) was a normal window. Inverted:
- Rust client (`crates/client/src/main.rs`): a test window unless `--user` is on the command line or `MC_NO_FOCUS=0`
  (`MC_NO_FOCUS=1` still wins over `--user`). The launcher (`game.rs client_command`, also `env_remove("MC_NO_FOCUS")`),
  `package_personal.py` play.bat and `tools/friend/README.txt` pass `--user`.
- A test window opens with `with_active(false)` and never calls `set_cursor_grab`, `set_cursor_position`, `set_cursor_visible` or
  `set_fullscreen` (`set_grab` and `toggle_fullscreen` return early). Before, it grabbed once it happened to have focus.
- Original Java client windows (screens oracle, perf bench, reference client, p7 portal, gap probe): one helper,
  `tools/scripts/bgproc.py` (`popen_background` / `run_background` / `call_background`): STARTUPINFO `SW_SHOWNOACTIVATE`, and
  `MC_NO_FOCUS=1` added to the child's environment. Every client launch in tools/scripts goes through it (the old `no_activate`
  copies in screens.py / perf_bench.py are aliases of it).
- `.claude/agents/porter.md`: one rule, never start a client window except through the helper / harness, never pass `--user`.
**Why not minimised (`SW_SHOWMINNOACTIVE`).** A minimised GL window renders at size 0 and breaks the screenshots; SW_SHOWNOACTIVATE
shows the window on top without activating it.
**Evidence.** See the commit message (foreground window and cursor position recorded before / after screens and a live check).
