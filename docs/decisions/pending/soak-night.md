# SOAK-NIGHT decisions (tools/scripts/soak_night.py, docs/SOAK_SERVE.md "Overnight soak")

- **No End visit, no `--systemd` agent in the first version.** No console command crosses dimensions; the Nether comes from the P7 portal save
  (`tools/screens/build_world.py p7portal`: walk in, die in the Nether, respawn). The agent runs in user mode (`install --no-systemd`) next to the VM
  lane; a dedicated VM can run `sudo mc-agent install` by hand and point `agent_soak --addr` at it.
- **PC bots need `mc_bot.exe`:** `cross_build.py --extra-exe mc_bot.exe` (new, optional flag; nothing else in cross_build changed). Without the exe the PC jobs
  run without bots (the VM lane covers the bots).
- **Frame time from `MC_PHASE_LOG`**, not `MC_FRAME_LOG` (that one writes only at exit). VRAM = Windows `GPU Process Memory` counter (the client prints none).
  The pc_gate LOW POWER mode (4 cores, EcoQoS) is left on: the frame times are those of a weak machine, which is the target.
- **Verdict rules (defaults, all flags):** PANIC / crash / not ported / Vulkan error lines = FAIL; `[lod-*]` error lines and a script still running 5 min after its
  deadline (ticks slower than 20/s) = WARN; client RSS / VRAM slope over 400 MB/h after 30 min = FAIL; LOD cache folder over budget +15 % = FAIL; no frame for
  150 s = FAIL (frozen); kill -9 integrity problems = WARN, graceful-stop integrity problems = FAIL.
- **Worlds, LOD caches and phase logs of the PC jobs go to D:/mc-offload/scratch/soak-night-<date>/ and are deleted per job** (`--keep-worlds`); logs, series.jsonl
  and screenshots stay in the report folder.
- `agent_soak` (crates/mc-agent/src/bin) is a second test-only bin of mc-agent (like `fake_serve`); `cross_build.py` builds `--bin mc-agent` only, so it never ships.
- Chunk integrity check accepts zstd-framed chunks by their magic only (the VM python has no zstd module); gzip / zlib chunks are decompressed.
