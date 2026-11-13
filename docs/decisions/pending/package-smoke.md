# package_personal smoke test (review-1113 blind spot 1)
- `tools/scripts/package_smoke.py`, called from package_personal.py after the exes are known and BEFORE the zip is written / VERSION bumped (a bad exe is never packed; exit 4). Nothing in land.py / preland.
- Uses existing hooks only: `--open new:3:creative` (integrated server, saves "Preview 3"), `--do` steps (`wait`, `inv`, `untilscreen`, `esc`, `quit`), `--connect`, mc_serve `--host 127.0.0.1` + console `stop`.
- "120 frames" = `wait:120` script steps (run per frame once the world is ready); the check is the Vulkan line, the quit step reached, exit 0, no panic / crash report, level.dat saved, 120 s budget.
- Validation count: the user's PC has no validation layer, so it is OFF by default; `--smoke-validation` turns it on and fails on errors > 0.
- The real smoke is not run by the builder (GPU task for the coordinator's next package); unverified live: `wait` counts frames vs ticks, `esc` closes the inventory, an unfocused window does not pause (options.txt sets pauseOnLostFocus:false).
- `--no-smoke` skips. Logs stay in run/package-smoke/.
