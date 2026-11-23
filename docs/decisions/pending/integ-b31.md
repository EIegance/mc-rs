# integ-b31 (dim-sync-fix + sound-fix-1122 + ench-fix-1122 + worldgen-fix-b)

- COMPAT: dim-sync (`MCRS|Vehicle` v2) and ench (`MCRS|Ench` v2) both raised 47 -> 48; integ-b29 took 48, so ONE bump to 49 here. Channel versions untouched (separate channels).
- tracker.rs conflict: main moved `prec_flush` from `tracker_update_moved_player` into `entity_map_tick`; ench's `ench_quote_flush` now follows it there.
- Voice test `ptt_tests::key_presses_open_no_device_restart_no_stream_and_leave_no_step_in_the_output` (key edges (2,2) vs (3,3)): NOT DS3.
  The test never touches window input (it sets `engine.shared.set(.., key_down, ..)` directly); the voice thread polls the key level
  every ~5 ms and counts edges, so on a loaded VM a 100 ms press fell between two passes. Fix: the test holds each press until the
  engine saw it (press + gate start) and waits for the release/gate end before the next press; asserts unchanged.
