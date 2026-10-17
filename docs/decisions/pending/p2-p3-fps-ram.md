## D-pending: uncapped frame rate option and launcher RAM setting (P2, P3)

**What.** P2: the Rust client gets an opt-in uncapped mode, `--uncapped-fps` or `MC_UNCAPPED_FPS=1`. It turns vsync off
(`SwapInterval::DontWait`, whatever `enableVsync` says) and skips the vanilla `Display.sync` (the `fpsLimit` target, and
the title screen's 35). The options file keeps its values. The launcher's "Rust port" block has a checkbox that sets
`MC_UNCAPPED_FPS` to 1 or 0 on every Rust launch (the variable is always set, as `MC_BG_FPS` is, so a launcher
environment never leaks into an instance). The `MC_BG_FPS` background cap is unchanged and still applies while the
window is unfocused. Defaults are unchanged (vsync on, `fpsLimit` as saved).

P3: the launcher's existing "Memory (MB)" setting is `-Xmx<N>M` for both Java launches (client and server), via
`game::xmx_arg`. The launcher sets no `-Xms`, so none is added. The setting was already persisted in `launcher.json`
(serde default 1024 for older files); a test now pins the round trip.

**Why.** The in-world cap is vsync at the monitor's refresh (60 Hz on the user's PC) and the `fpsLimit` sync; an
opt-in switch lets perf runs measure the frame cost without touching the game's behaviour or the parity defaults.

**Finding on RAM.** The Rust client has no JVM heap, so `-Xmx` does not apply to it. Its memory is native
allocations, which the launcher does not limit. The field stays visible for both builds; its tooltip says it does not
limit the Rust client. A native limit (job object) would be a separate, non-vanilla feature and is not done here.

**Alternatives.** A launcher-only `Display.sync` change was rejected: the client owns the swap interval and the sync.
`--uncapped-fps` on the launcher's command line instead of the env: rejected, the env is always set so the checkbox
cannot be overridden by an inherited value.

**Evidence.** Unit tests (GCP, see the report): `uncapped::tests` (flag, env, parsing); launcher
`the_memory_setting_is_the_java_heap_limit` (client and server command lines carry `-Xmx2048M`, the Rust command none),
`the_rust_client_gets_the_uncapped_switch` (env `0`/`1`), `the_ram_and_uncapped_settings_round_trip`. The launcher's tests
use a scratch project folder with stand-in jars, so they do not depend on the game files.

**Not done.** Frame pacing is not measured here (no GUI run, as the brief asks). With DWM composition on Windows, a
swap interval of 0 may still be paced by the compositor for windowed presentation; check with a perf capture on the PC.
