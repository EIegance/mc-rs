# Build-level performance of the shipped programs (2026-11-13)
Code of all rows: dbe0dc50f, `dist` profile (thin LTO, cgu 1), x86_64-pc-windows-gnullvm, client + mc_serve built per variant on the VMs, run on the PC
(RTX 4060 Ti, other agents' clients share it: noise ~5-10 % per run). Tick-thread mean of the server generating a fresh world (MC_TICKSTAT, `pgo_collect.py gen-ab`,
3-4 interleaved rounds, ms): base 6.4 / 6.7 / 6.7 / 6.4 / 6.6 / 6.3 (mean 6.5).
| step | result | decision |
|---|---|---|
| 1 fat LTO (`CARGO_PROFILE_DIST_LTO=fat`) | tick 6.6 / 6.6 / 6.2; client 35.8 MB vs 38.1; build +28 % (ibm VM) | not shipped: no measurable speed win (as 2026-11-07) |
| 1 panic=abort | impossible: the client uses catch_unwind (pick-block, remote packets, client_light) | no |
| 1 cgu=1, thin LTO | already in `dist` | kept |
| 2 PGO (llvm, `-Cprofile-use`) | worldgen tick 6.0 / 5.9 / 6.0 / 6.0 = -8 %, p99 47-68 -> 43 ms; farm client (player in the room) cpu_total 0.351 -> 0.296 ms (-16 %), entities 0.148 -> 0.118 ms (-20 %); client exe 38.1 -> 34.5 MB; farm server tick 1.23 -> 1.19 ms (noise); GPU gate fps equal (GPU-bound) | **default of cross_build.py / package_personal.py** when `vendor-private/pgo/mc.profdata` exists |
| 3 BOLT | `llvm-bolt` rewrites ELF (and recent Mach-O) only, no PE/COFF: not possible for the Windows programs | not tried |
| 4 target-cpu x86-64-v2 / v3 | tick v2 6.6 / 6.6 / 6.4, v3 6.5 / 6.6 / 6.2: within noise of base; gate fps equal | not shipped; no second binary / runtime dispatch needed |
Chunk-fill main-thread ms (chunk_insert_bench sp, 2 interleaved rounds): RD16 base 44 / 53, PGO 63 / 64; RD32 base 111 / 102, PGO 91 / 108 = noise, no claim.
The bench scenes are light on the client (cpu_total 0.3 ms): the user's CPU-bound play scene (a populated world, RD high) is not reproduced by any scene here; the PGO gain
there is unmeasured. Say if a heavier client scene exists and it can be re-measured (`pgo_collect.py server-ab --spot ...` / gpu_gate).
## PGO workflow (profile data never in git: vendor-private/pgo/mc.profdata + .json)
1. `python -I tools/scripts/cross_build.py --pgo-gen --out D:/mc-offload/pgo/exe` (instrumented client + server, VM build ~10-30 min). Only Rust code is instrumented
   (`-fno-profile-generate` for cc-rs' C: clang-19-instrumented zlib / mimalloc + rustc's newer profile runtime crashed in `__llvm_profile_instrument_target`).
2. `python -I tools/scripts/pgo_collect.py run --exe-dir D:/mc-offload/pgo/exe` (~12 min on the PC: farm, gen, gate scenes), then `... merge --commit <sha>`
   (llvm-profdata of the rustc toolchain on the VM; the profile is for any later commit, changed functions just lose their profile).
3. `cross_build.py` / `package_personal.py` pick the profile up; `--no-pgo` builds without; `--pgo FILE` another file. Refresh after big hot-path changes
   or a rustc bump. Not covered by any scene (the PGO build treats never-run code as cold): Nether / End worldgen, GUI screens, rare mobs.
