# PC low-power game sessions (pc-low-power, 2026-11-23)

User ask: LOD tests / screenshots on the user's PC are CPU heavy; cut energy use of agent sessions, even if slower. Normal play untouched.

Decisions (spec did not settle):
- Default ON for every gated session (agents), benches included; `--full-power` / `MCR_PC_FULL_POWER=1` / `bgproc.mark_bench(full_power=True)`
  restore today's behaviour. Benches measuring frame time must pass it and say the mode (the `[pc-gate]` line and `MCR_PC_POWER=low|full` show it).
  Existing bench scripts were NOT edited: they now run low-power unless their runs set MCR_PC_FULL_POWER=1 (coordinator: decide per bench).
- Frame cap: no new client code. The client already has `MC_BG_FPS` (unfocused-window cap, 1..60); every test window is unfocused, so the gate sets
  `MC_BG_FPS=30`. `--screenshot` / `--scene` oracle runs ignore it by design (they render N frames and exit); scripted runs (`MC_BENCH_SPEC`) obey it.
- Threads: `MC_LOD_MESH_THREADS` and `MC_PERF_WORKERS` existed; added `MC_LOD_SEED_THREADS` (client, `thread_count_env`, default unchanged). The
  gate sets all three to 2 (`MCR_PC_LOW_POWER_THREADS`). Env values the caller sets itself win (setdefault).
- Affinity: 4 highest logical cores (`MCR_PC_LOW_POWER_CORES`), never more than the existing half-machine fraction; `MCR_PC_FULL_CPU=1` still means no mask.
- EcoQoS is applied to the launched process only (not to a child it spawns, e.g. a client's local server).
- LOD cache between runs: already the behaviour of the scene scripts (game folder kept); documented in COMMANDS.md. Headless VM seedgen
  cache copy NOT built: the cache is tied to the exe build / sampler version, so it is not straightforward.
No registry row, no packet, no COMPAT bump (tooling and one env knob).
