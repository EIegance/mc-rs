# compile-srv-tick (findings 2-5 of server-tick-audit-1123), measured on oracle (user-space instructions, tick thread)

All four commits kept (each measures a win); no behaviour change, packet order unchanged.

| finding | scene | before -> after |
|---|---|---|
| 2 tracker moved-player pass | perf_probe `busy crowd`, 8 flyers at 1 block/tick, 2360 entities (crowd phase) | 124.79 -> 124.37 Minsn/tick (-0.42 M, +0.34 %) |
| 3 far ring offsets cached | one centre change, view 10, far 80 (micro) | 6 970 000 -> 73 instr (far 40: 1 499 000 -> 80) |
| 4 light resend over the marks | 8 flyers, 2275 held chunks, 5 marks (micro) | 319 088 -> 3 531 instr/tick |
| 5 slim mirrors | 2048 ghosts + 4 away players (micro) | ghost refresh 106 644 -> 46 422 instr/tick; map mirror of 4 players 24 196 -> 0 (no holder) / 11 921 (holder) |

Findings 3-5 are invisible in the probe's crowd/busy scenes (0.00 % there: no far ring, no light marks, one dimension), so they were measured with scratch micro benches
(not committed; branches scratch-micro-new / scratch-micro-old). The probe has no village scene; villagers are tracked entities, so finding 2 scales with E.
Test fix: `tracker_moved_tests` set `arbitrary_attr_hashes` before the logins (the setup panicked, no weakening); `foreign_view_tests` got a type alias (clippy).
