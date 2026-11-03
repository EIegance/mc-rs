# load-hitch: frame spikes while new chunks stream in (user playtest: "the slowing down when loading new areas")

**Tool**: `tools/scripts/load_hitch_bench.py` (flight over the `chunk_insert_bench.py gen` world, frame log + `#bt`; `run`, `table`, `spans`, `tp`). PC, shipped build
(perf-layer, Vulkan modern), 854x480 background window, unlimited fps, defaults. Flight: 500 ticks standing, then 500 ticks at 1 block/tick into ungenerated terrain
(775 to 961 columns arrive, the integrated server generates them). Client = main as of 2026-11-02 17:38 (before FOV-FIRST; no newer Windows build exists and cargo is not run on the PC).

## Step 1: on this PC (16 logical cores) there is no hitch to cut
Flight window, singleplayer; dedicated server on 127.0.0.1 (`mc_serve` of 10-25) shows the same.

| mode | RD | frames | p50 ms | p99 ms | max ms | >16.7 | >25 | gpu p99 / max ms |
|---|---|---|---|---|---|---|---|---|
| sp | 12 | 13878 | 1.28 | 5.64 | 10.4 | 0 | 0 | |
| sp | 16 | 14301 | 1.28 | 5.50 | 9.4 | 0 | 0 | 3.9 / 8.8 |
| sp | 24 | 14112 | 1.35 | 5.53 | 15.4 | 0 | 0 | |
| ded | 12 | 17551 | 0.97 | 4.91 | 10.1 | 0 | 0 | |
| ded | 16 | 15492 | 1.17 | 5.09 | 9.0 | 0 | 0 | |
| `/tp` 2000 blocks into new terrain, 700 columns, sp 12 / 16 | | 5629 / 6209 | 1.59 / 1.51 | 5.58 / 5.29 | 8.0 / 7.6 | 0 | 0 | |

Main-thread stages in the flight (RD 24, mean / p99 / max ms): `updatechunks` (meshing under the fill budget) 0.31 / 2.1 / 5.3, `terrain` 0.07 / 0.12 / 2.1, `ticks` 0.03 / 1.4 / 3.5,
`net_tick` 0.009 / 0.24 / 1.4, `chunk_notify` 0.001 / 0.04 / 0.1, `net_apply_chunk` 0.003 / 0.01 / 1.1, `graph_build` and `chunk_pump` under 2 ms. 10944 of 12454 sections were meshed
ahead on workers (RD 12); the few `updatechunks` frames of 3 to 5 ms hold 1 or 2 sections (the upload of a section, not its compile), 15 to 24 frames in 14000. Nothing is over the
~4 ms line that is worth spreading: the leads (chunk_notify, section graph, far ring, buffer growth) are all under 2 ms.
Only one-time costs are long: the first frame (310 to 360 ms: GUI/atlas set-up) and the first meshing frame after the join (70 to 126 ms in `updatechunks`, 12 columns: first use of the
GPU arenas and the mesh workers; the second and third teleports do not show it).

## Where the user's slowdown comes from: starved frame thread
The frames above are CPU-clean; the 30 to 80 ms frames in other runs have 5 ms of CPU and 25 to 70 ms of waiting. With the process on 2 cores (affinity 0x3, `MC_PERF_WORKERS=1`, a
dual-core machine; the PC's other agent jobs and the user's apps do the same on a busy machine) the frame thread has the same priority as terrain generation, region reads, zlib, the
chunk decoder, the integrated server thread and gets a core only after a scheduler quantum.

| 2 cores, 1 worker per pool | RD | p50 | p99 | max | >16.7 | >25 | >33 |
|---|---|---|---|---|---|---|---|
| before (normal priority) | 12 | 1.44 | 8.79 | 38.3 | 18 | 8 | 3 |
| frame thread above normal | 12 | 1.63 | 7.82 | 16.9 | 1 | 0 | 0 |
| before | 16 | 1.73 | 9.10 | 77.1 | 27 | 12 | 6 |
| above normal | 16 | 1.84 | 7.85 | 14.9 | 0 | 0 | 0 |
| before | 24 | 1.72 | 9.21 | 42.3 | 23 | 12 | 6 |
| above normal | 24 | 1.85 | 8.03 | 21.1 | 2 | 0 | 0 |

Same chunks arrive in the same 25 s (775 / 961 / 961 columns), so the fill is not slower; the median frame is 0.1 to 0.2 ms longer because the frame thread now wins cores from the workers.
(With the process on 4 cores there was no frame over 15 ms already; the 16-core PC is unchanged.)
The "after" rows were measured by raising the same thread from outside (`SetThreadPriority(main, ABOVE_NORMAL)` on the running `mc-client`, PowerShell), the code below does the same in-process;
no Windows build of the change was made (no cargo on the PC). Check on the next user build.

## Fix
`client/src/main_priority.rs`: the frame thread (`main`) runs at `THREAD_PRIORITY_ABOVE_NORMAL` when the performance layer is on (`perf_layer`, default on) and the machine has >= 2 cores;
`MC_MAIN_PRIO=0` turns it off. Windows only. Changes only when the thread gets a core. No new setting: it belongs to the Performance Layer row (workers vs frame thread).

## Decisions / open
- No registry row of its own (it is part of what the Performance Layer does); say if you want one.
- Single-core machines are left alone (the server thread could starve behind a frame loop that never sleeps).
- The server thread and the other pools stay at normal priority (lowering the pools' threads alone did not help: 21 frames >25 ms vs 24 before).
- Not found: a spike in the leads you listed on a fast PC. If the playtest PC is not dual-core, ask for its frame log (`MC_FRAME_LOG`) of a hitch; `load_hitch_bench.py spans` reads it.
