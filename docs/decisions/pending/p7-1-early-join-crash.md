## D-pending: P7-1 early-join crash - not reproduced; the client now writes a crash report

**What.** The Rust client crashed when joining a server right after start (playtest 7). Not reproduced with the current client
(v0.6.7, OpenGL and Vulkan), the v0.6.5 dist client (`--connect` on the first frame), mc_serve or the original server.jar,
a fragmenting/delaying TCP proxy, launcher-style flags (stats dir, ctrl sprint, occlusion culling, graphics file, piped stdio,
CREATE_NO_WINDOW), the join at 0..150 frames after the window, a double join (two connections), click sound before the join,
an unreachable port and an unknown host (both show the failure screen).
**Done.** (1) A panic of the main thread now ends the client with `crash-reports/crash-DATE-client.txt` (message, place,
backtrace; `mc_server::crash` hook + `catch_unwind` around `run_app`, exit -1) - until now the only trace was stderr in the
launcher's log. (2) `tools/scripts/check_early_join.py`: server list first, join after N frames, both renderers, asserts
joined / alive / no panic / no report, and that `MC_MENU_DO=panic` writes the report. New harness steps: `MC_MENU_DO`
`wait:N`, `screen:join`, `screen:join2`, `panic`.
**Why.** No log from the playtest; an unknown cause cannot be guessed into a "fix" (rule 5).
**Open.** Next occurrence: ask for `crash-reports/` in the game folder (or the launcher's log). Untested suspects: the Windows
firewall prompt on the first UDP bind (LAN detector) of a new exe, a remote server's latency/load, a populated world.
**Evidence.** check_early_join.py EARLY JOIN OK (gl + vulkan, waits 0/3/5/12); client tests 883 passed (aws); clippy OK.
