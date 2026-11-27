# Oracle-backed runs on a Linux cloud machine

This page covers capturing goldens from Mojang's original jars, running the differential tests and running a
mutation run on a fresh Linux machine. The machine starts with no Mojang files and no oracle data. The Windows set-up
(CLAUDE.md "Commands") is unchanged.

## Status

| Part | State |
|---|---|
| `tools/scripts/cloud_setup.sh` (toolchains, reference jars, capture) | written; the Azul lookup and the version checks were tested against the live API and local JDKs; **no full Linux run yet** |
| Linux fixes in `testpar.py`, `mutate.py`, `tools/env.sh`, `setup_reference.py` | in; the Windows paths are unchanged and were smoke-tested on Windows |
| End-to-end pilot (capture 3 suites, tests, D203 mutants) | **pending**: the first pilot agent ran on the Windows host. WSL was refused by its sandbox and the Docker daemon was off, so it had no Linux machine |

Fill in the timings below on the first real cloud run (`target/cloud-setup/timings.txt` records them).

## Never in git, never in an artifact

Nothing from Mojang goes into git or into an artifact: no jars, assets, decompiled source, goldens or worlds.
`.gitignore` covers `vendor-private/`, `reference/`, `oracle/golden/`, `oracle/build/`, `tools/jdk/`, `tools/bin/`,
`tools/rust/`, `target/`, `*.jar` and `*.mca`. Run `git status` before every commit. The jars come from Mojang's own
servers (`setup_reference.py fetch`: piston-meta and resources.download.minecraft.net, the way a launcher gets them).
Accounts are offline only, and nothing contacts Mojang or Microsoft auth or session servers.

## Run it

```bash
# needs: curl tar git cc (build-essential) sha256sum python3>=3.10; Debian/Ubuntu: apt-get install -y curl git build-essential python3
tools/scripts/cloud_setup.sh -j 4 worldbowench worldboltmix worldthornsmm     # steps 1-2 + the goldens this run needs
. tools/env.sh                                                                  # toolchains for this shell
cargo test --release -p mc-server --test oracle_bowench --test oracle_boltmix --test oracle_thornsmm
python3 -I tools/scripts/mutate.py tests/mutants/D203.py --test mc-server/oracle_bowench \
    --test mc-server/oracle_boltmix --test mc-server/oracle_thornsmm -n $(( $(nproc) / 2 )) --recheck
```

`cloud_setup.sh` is idempotent: a second run skips everything that is already in place. It does the following:
1. **Rust:** rustup into `tools/rust/{rustup,cargo}` (the same layout as Windows, so `testpar.cargo_env` and
   `tools/env.sh` find it). It installs the exact version pinned in the repo's `rust-toolchain.toml` (`channel`) and
   makes it the default; never `stable`, never `rustup update` (see "Rust version" below).
2. **JDK 8 (D3):** Azul Zulu `8.0.504` (`MCR_ZULU8_VERSION`) for Linux on this architecture (glibc, not musl) goes
   into `tools/jdk/zulu8`. The archive is checked against the `sha256_hash` from
   `api.azul.com/metadata/v1/zulu/packages/<uuid>`.
3. **Java 17+ for the build tools:** the script uses `MCR_TOOL_JAVA`, else `java` on PATH if it is 17 or newer.
   Otherwise it installs Zulu 17 into `tools/jdk/zulu17`, which `tools/env.sh` then exports as `MCR_TOOL_JAVA`.
4. **Reference jars:** `setup_reference.py fetch mappings tools remap`, each stage retried up to 5 times with a
   back-off, because the Ornithe maven sometimes stalls. Downloads now time out after 120 s instead of hanging. The
   probes need only `reference/jars/{client,server}-named.jar`, `feather` and the nests. `decompile`, `compile` and
   `verify` are not run.
5. **Goldens:** for each suite argument it runs `oracle.py -j N SUITE ...`. Every suite is captured twice and
   compared, so a non-deterministic capture fails the step.

## Timings and disk use

Timings and sizes are from the first cloud run on Ubuntu (Oracle Cloud, 20 vCPU), 2026-10-14. The mutation wall times are in `docs/MUTANTS_VM.md`.

| Step | Time | Disk |
|---|---|---|
| Rust (rustup, minimal profile, the pinned version) | 8 s | 1.4 GB on the VM (`tools/rust`) |
| Zulu 8 / Zulu 17 | 4 s / 6 s | 528 MB on the VM (`tools/jdk`, both) |
| `fetch` (jars, libraries, legacy assets) | 17 s | 279 MB on the VM (`vendor-private`) |
| `mappings`, `tools` | 8 s / 5 s | 48 MB on the VM (`reference`) |
| `remap` | 12 s | included in `reference` above |
| capture bowench + boltmix + thornsmm (`-j 4`, twice each) | 12 s | 205 MB goldens on the VM (`oracle/golden`, 69-75 MB each); 2.8 GB after the later suites |
| `cargo test --release` of the 3 tests (cold build) | 35 s (pilot, compile included) | 351 MB `target/` |
| D203 mutation run (55 mutants, `--recheck`, `-n 4`) | 440 s | `mcwt` 11 GB (`du`, mid-backlog, all worktrees) |

Mutation worktrees go to `<checkout>/../mcwt/w<N>` with `target<N>` next to them (`$MCR_WT` overrides). Reports go to
`<that dir>/reports/<list>-<timestamp>/`. The heavy-run lock slots are in `/tmp/mcwt-locks` (`MCR_LOCK_DIR`).
sccache is used only if `tools/rust/sccache/sccache` exists, with its cache in `/tmp/mcwt-sccache` (40 GB cap). `cloud_setup.sh`
installs it (step `sccache`: Mozilla's v0.18.0 musl release, SHA-256 checked); every job started by `remote.py` sources `tools/env.sh`,
which sets `RUSTC_WRAPPER`, so test / clippy / verify / perf / capture / mutate builds all share one cache across targets and
snapshots. `remote.py sccache` shows hits and size; `--no-sccache` on `test` / `clippy` builds without it.

## Mutation baseline

`mutate.py` runs the unmutated `--test` list once before any mutant. A failing test there (a missing golden is the
usual cause) refuses the run with exit 2 and names the tests; the log is in the report dir as `baseline.log`. Pass
`-- --allow-baseline-fail` (through `remote.py mutate`) to drop the failing tests instead: a warning is printed and
the names go into the summary line. A mutant whose failures all panic with `cannot read golden file` is `INVALID`,
not `KILLED`. `--cmd` and `--testpar` runs cannot be narrowed, so their baseline must pass.

VM evidence (Oracle VM, code commit 900b417):
- Missing golden (`D192c_soak.py`, `--test mc-server/oracle_bowench --test mc-server/oracle_soak`): refused, exit 2,
  "Failing: mc-server/oracle_soak"; no mutant ran. `worldsoak.golden` is absent on the VM.
- Allowed (`_probe_invalid.py`, one mutant renaming bowench's golden, `-- --allow-baseline-fail`): baseline ok with
  "excluding 1 test(s)" (oracle_soak), the mutant reported `INVALID` with the `cannot read golden file` panic.
- All goldens present (`D203.py`, `--test` bowench, boltmix, thornsmm, `-n 4 --recheck`): baseline ok, all mutants run;
  `summary D203: {'SURVIVED': 14, 'KILLED': 41}`, recheck 14 with 0 FLAKY, 0 INVALID, 431 s. The report is on the VM
  (`~/mcwt/reports/D203-20261015-030134`) and was fetched to `U:/mcwt/reports/`.

`docs/MUTANTS_VM.md` lives in the main checkout only and is not updated here; its validity table predates this check.

## Limits

- **No full golden set.** The local `oracle/golden` is about 23 GB. In the cloud, capture only the suites a slice
  tests (`cloud_setup.sh SUITE ...` or `oracle.py -j N SUITE ...`). Every capture costs a JVM run per suite, twice.
- **Goldens stay on the machine.** They are Mojang-derived output. A cloud golden and a local golden of the same
  suite should be byte-identical (the same Zulu 8 build and a deterministic harness, D161), but this is not checked
  yet: compare the `MANIFEST.sha256` lines by hand on the first run.
- **Server suites only.** The client `Probe` suites and the screenshot oracle (`screens.py`, D155) need LWJGL and a
  display. `fetch` takes the Windows natives (`rules_allow` evaluates the version JSON for Windows), so client and
  renderer work stays local. So do the launcher, `play-sandbox.bat` and `mc-client` screenshots.
- **Memory:** testpar now reads `MemAvailable` on Linux and keeps its 3 GB reserve. Long suites declare `"heap"` (up
  to several GB per JVM). Size `-j` for the capture accordingly.

## Linux portability (what changed)

- `testpar.py`: `free_mb` reads `/proc/meminfo` (before, it was "unlimited" off Windows). The peak memory per test
  comes from `os.wait4`'s `ru_maxrss` (before, it was 0 off Windows).
- `mutate.py`: on POSIX each test command runs in its own session, and a timeout kills the whole process group.
  Before, only the shell was killed, which left cargo and the test binary holding the output pipe.
- `tools/env.sh`: picks `sccache` versus `sccache.exe` and the cache directory by OS, exports a project-local
  `tools/jdk/zulu17` as `MCR_TOOL_JAVA`, and returns 0 when sourced (safe under `set -e`).
- `setup_reference.py`: downloads time out after 120 s (`URL_TIMEOUT`).
- Already portable, unchanged: `worktree.py` (symlinks instead of `mklink /J` junctions off Windows, a `kill(pid, 0)`
  liveness check, `<checkout>/../mcwt`), the heavy-slot lock (`fcntl.flock`), the priority (`os.nice(10)`, which the
  children inherit), `oracle.py` (`JDK8/bin/java` resolves on both), `mutgen.py`. `mutate.py` has no WSL-specific
  `bash` handling; on Linux `--cmd` runs through `/bin/sh`.

## remote.py: the PC hands its heavy jobs to the VMs (D218)

`tools/scripts/remote.py` drives the Linux VMs over ssh. **AWS was shut down on 2026-10-28 (credits). The default VM is `azure` (see "Azure build VM" below); `--vm oracle` is the second.** The old default, the EC2
m7g.4xlarge in us-east-2 (key `~/.ssh/mcrs-aws.pem`, all goldens), is gone: its goldens were copied AWS -> Oracle, and the
AWS-only ones are backed up to `D:/mc-golden-backup/aws`. `--vm aws` is still a name `remote.py` accepts, but it no longer
answers. Oracle (x86_64, 20 vCPU / 48 GB, key `~/.ssh/oracle_build.key`) runs all jobs and the mutation runs. `--vm gcp` (the old 48 vCPU VM) stays in `VMS` only until its
access ends; no brief points at it any more. The repo is `~/mc-rs` on each; it has no GitHub
access, so new commits travel as an incremental `git bundle` (scp, `git fetch` into `refs/pc/*`). Goldens, jars and
decompiled sources are fetched or captured on the VM and never copied off it. Only reports come back.

| Command | What it does |
|---|---|
| `remote.py verify [REV] [--vm] [--no-clippy]` | sync, then `verify.py` on a VM snapshot (both testpar profiles + clippy); fetches `verify-<rev>-<vm>.json/.txt` into `U:/mcwt/reports/`; last line `VERIFY OK <rev> in Ns` or `VERIFY FAILED ...` (chains with `grep -q "VERIFY OK" && git push` work) |
| `remote.py test [--vm] -- <testpar args>` | the working tree as it is now (HEAD, or a temporary commit holding uncommitted and new files, `.gitignore` respected; your index, branches and stash are untouched) in a per-checkout snapshot `~/mcwt/s-<checkout name>` with its own target dir, so repeat runs are incremental |
| `remote.py capture SUITE... [-j N]` | `oracle.py` on the VM from the same snapshot (new Scenario / suite files included); goldens land in `~/mc-rs/oracle/golden` there |
| `remote.py mutate FILE --test T... [-n N]` | `mutate.py` on the VM (worktrees `~/mcwt/w<N>`); the report directory comes back into `U:/mcwt/reports/` |
| `remote.py status` (also the VM's rustc against the pin: a WARNING line on a mismatch) / `clean [--days N] [--full]` / `sync [REV]` / `attach JOB` | load, running jobs, disk, goldens / remove snapshot, mutation and target dirs idle for N days (default 3; the verify / clippy targets stay unless `--full`), old jobs, bundles / only ship commits / follow a job again |

How it behaves:
- Jobs run detached (`setsid nohup`, log + exit code under `~/mcwt/jobs/<id>/`). The client polls the log every 8 s, so a
  dropped connection or ctrl-C does not kill a job; `remote.py attach JOB --vm gcp` re-attaches. Brief ssh failures are retried.
- Whole-suite runs take the D189 heavy slots inside `testpar.py` (`/tmp/mcwt-locks`, `MCR_HEAVY_SLOTS`, default 2), so remote
  jobs and the Haiku jobs on the same VM queue ("all N slots busy; waiting") instead of thrashing. Check `remote.py status` first.
- Goldens missing on the VM make that oracle test fail (the golden file is absent). Capture the suite first
  (`remote.py capture world<x>`), or use the VM that has it (`status` shows the golden count).
- Disk: the AWS disk is 290 GB (the Oracle one smaller). A target dir is 10-20 GB per profile; run `remote.py clean` regularly (nothing else deletes them).
- Local only: `screens.py`, live client checks, the sandbox, release builds for the user.

### remote.py: first runs (GCP, 2026-10-14)

- One-time VM set-up: `sudo apt-get install libasound2-dev pkg-config libudev-dev libx11-dev libxkbcommon-dev libwayland-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev libssl-dev` (the `client` crate's alsa-sys needs
  them; done on the GCP VM, **not yet on the Oracle VM**). Windows-only examples (`perf_probe`, `zbench`) now build on Linux (stub `main`).
- `remote.py verify HEAD --vm gcp`: cold build 80 s, tests 142 s wall, 222 s in all (local: ~8-10 min), 1208 jobs (both profiles).
  Result **VERIFY FAILED**: 1172 passed, 36 failed = 18 tests x 2 profiles, all from the Linux set-up, none a Rust regression:
  - **Linux-captured goldens differ from the Windows ones**: 224 of the 283 goldens differ in size (headers equal), e.g. `worldplace` 67609990 vs 67539077 bytes.
    The same original jar and Zulu 8 give different output on Linux (Math intrinsics / libm are the likely cause; to be run to ground). Failing: oracle_adventure, cmds3 (1 ulp in an entity double),
    death, farmland, furnace, namedkill, naturaljockey, place, protect, skeleton, soak, survival (hazards), wolves, d172_nbt, and the client unit test `a_sandbox_throw_follows_the_original` (uses a golden).
  - `oracle_math` (`wrapDegreesF` inf: the NaN sign bit differs between the golden (f:ffc00000) and the Rust result (f:7fc00000)) and `oracle_strict_trig` ("java.lang.Math facts changed") differ on Linux: the platform's NaN/libm behaviour.
  - `packets.golden` (+ the stray `-j.golden`) is missing on the VM: capture it (`remote.py capture packets`).
  So a green remote verify needs goldens that match the Windows ones; until then use it for everything else (the other 1172 jobs pass) and run the PC verify before pushing.
  - **Explained in D220:** the Linux JDK draws one identity hash fewer on the main thread than Windows; the probe now makes up for it, and
    Linux captures are byte-identical to the Windows goldens (re-capture a suite on the VM with the current probe before trusting its golden there).
    What is left is genuine Linux JVM math (`Math.sin` / `cos` via x87 for |x| < pi/4, the NaN sign of `%`): `mc_jvm::java_math` (D240) now models both platforms; the suite `javamath2` is captured per machine (`remote.py capture javamath2 --vm gcp|oracle`), Intel and AMD differ in 2 of 126k x87 results, so each VM tests against its own golden.
    Compare one suite between machines without moving goldens: `python -I tools/scripts/golden_diff.py worldcmds3 gcp oracle` (or `local`, `gcp:/dir`).
- `remote.py test -- --profile release -k oracle_breed`: 60 s (incremental build) + 4 s. `remote.py capture decorators -j 4`: deterministic.

## AWS VM set-up (2026-10-20; redone twice the same day on new instances; the Arm one was replaced by x86_64 because the original server's captures differ on aarch64, so goldens must come from x86)

How `aws` was made a full replacement (repeat these steps for a new VM):
1. `apt-get install build-essential cmake pkg-config libssl-dev git python3 unzip xvfb mesa-utils libgl1-mesa-dri mesa-vulkan-drivers
   vulkan-validationlayers vulkan-tools libasound2-dev libudev-dev libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev
   libxkbcommon-x11-dev libwayland-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev linux-tools-aws linux-tools-common zstd
   rsync curl jq` (the Oracle list plus the client crate's X11 / wayland / alsa / udev dev libs; llvmpipe GL + lavapipe come with mesa).
2. `git init ~/mc-rs ~/mcwt`, `git config --global user.name/user.email`, `remote.py sync HEAD --vm aws`, check out the synced
   commit in `~/mc-rs`, then `tools/scripts/cloud_setup.sh -j 8` (Rust, Zulu 8 + 17, reference jars: 109 s).
3. Goldens: the VM-to-VM rsync from a VM that has them (`rsync -a --exclude region.tmp -e "ssh -i <tmp key>" ./ aws:mc-rs/oracle/golden/`,
   11 GB in 5 min, temporary key removed afterwards). From the PC the sources are `oracle/golden` plus `D:\mc-golden-backup\{pc,gcp,oracle}`
   (`backup_goldens.py`); their union has the same 632 names as the GCP set, except the 51 goldens captured after the backups.

## GCP retired 2026-11-22 (credit limit)

- `gcp` (mcrs-build) gets no new work from 2026-11-22: `remote.py` `DEFAULT_VM` and `AUTO_VMS` are now `civo`. `gcp` stays in `VMS`
  so its draining jobs can still be attached, followed and cleaned (`RETIRED_VMS` would refuse every ssh to it from its day).
  `gcp` left `GOLDENS_VMS`; its goldens are not used for new jobs. Default heavy VM: `civo` (below).

## GCP build VM `mcrs-build` (2026-11-06): the former default heavy VM

| | |
|---|---|
| Machine | GCP `mcrs-build`, us-west1-b, Ubuntu 24.04, x86_64, 16 vCPU, 47 GB RAM, 377 GB disk |
| Login | `ssh -i ~/.ssh/gcp_build mc-rs-gcp@136.87.183.194` (static IP); `remote.py` name `gcp` |
| Role | `remote.py` default (`DEFAULT_VM`), first of `AUTO_VMS`, in `GOLDENS_VMS`: preland, land checks, verify, tests, clippy, captures. The user's PC stays free |
| Org policies | the new organisation enforced "no external IPs" (`compute.vmExternalIpAccess`) and "require OS Login" (`compute.requireOsLogin`); the user overrode both on the project, then set the metadata `enable-oslogin=FALSE` and added the `gcp_build` key |

Set-up, as done (the Azure recipe below with user `mc-rs-gcp`): apt packages, `git init ~/mc-rs`, `remote.py sync HEAD --vm gcp`, `cloud_setup.sh -j 16` (about 3 min). Goldens: Oracle -> GCP rsync VM-to-VM with a temporary key made on Oracle (`~/.ssh/tmp_to_gcp`, removed from both sides afterwards), 1119 entries / 48 GB. Goldens the PC holds and Oracle lacks are recaptured on the VM when a test needs them.

## Cross build of the player programs (2026-11-07)

The PC runs no cargo (user 2026-11-06). `tools/scripts/cross_build.py` (also run by `package_personal.py`) builds the six Windows programs on `mcrs-build` for `x86_64-pc-windows-gnullvm` (llvm-mingw, UCRT) in the `dist` profile and fetches them to `target/cross/dist/`; the zip, signing and installers are made on the PC from them.
- VM set-up (done once; the script repeats it if missing): llvm-mingw 20241119 (UCRT) unpacked in `~/llvm-mingw` (the script downloads it; its `libunwind.dll.a` is removed so libunwind links statically), `rustup target add x86_64-pc-windows-gnullvm` (in `~/mc-rs`'s project toolchain). No Microsoft SDK or xwin, no licence to accept. C deps (zlib, mimalloc) build with clang; the job sets `CFLAGS_x86_64_pc_windows_gnullvm=-DUNALIGNED_OK`.
- Icons: `build-support/icon.rs` embeds the exe icon with winresource on any host (windres from llvm-mingw); the script copies the user's `.gib/icons` PNGs (own art, no Mojang file) to `~/mcrs-icons`. Mojang files (client.jar, sounds) never go to the VM.
- The programs import only Windows system DLLs (msvcrt, kernel32, bcryptprimitives ...): no MinGW runtime DLL, no vcruntime to ship (the script fails if one is imported). DWARF debug info is stripped on the VM (`--keep-debug` keeps it).
- Time (16 vCPU, warm dep cache): 3-5 min for the `dist` build; first cold build longer.
- PGO (2026-11-13, `docs/decisions/pending/build-perf.md`): `cross_build.py` builds the `dist` programs with `-Cprofile-use=vendor-private/pgo/mc.profdata` when that file exists (not in git); `--pgo-gen` makes the instrumented client + server, `tools/scripts/pgo_collect.py run` / `merge` collects the profile on the PC and merges it on the VM (rustc's llvm-tools). About -8 % server worldgen tick, -16 % client farm cpu_total, 10 % smaller client.
- Differences from MSVC: a crash backtrace has symbol names but no PDB lines. The plain `x86_64-pc-windows-gnu` target (mingw-w64 gcc, msvcrt) was used for 0.6.34 and was about 35 % slower in the entity / block-entity renderers (libm, memcpy): the script refuses a program that imports msvcrt.dll. Details: `docs/decisions/pending/cross-build.md`.

## Azure build VM (2026-10-28): the default heavy VM

| | |
|---|---|
| Machine | Standard D16as_v6, Ubuntu 24.04, x86_64 (AMD EPYC), 16 vCPU, 62 GB RAM, 495 GB disk |
| Login | `ssh -i ~/.ssh/mcrs-build_key.pem azureuser@20.3.145.205` (user `azureuser`, not `ubuntu`); `remote.py` name `azure` |
| Cost | $0.726/h while allocated. **Deallocate it from the Azure portal when idle** - a shutdown inside the OS (`shutdown`, `poweroff`) still bills compute |
| Role | `remote.py` default (`DEFAULT_VM`), first of `AUTO_VMS`, in `GOLDENS_VMS`: preland, the land check, `land.py --full`'s verify, tests, clippy, captures. The screenshot pass of `land.py --full` stays on the PC (GPU) |
| Not for | `remote.py perf` / `perf_serve.py` / `soak_serve.py` instruction counts: the VM exposes no PMU (`perf stat -e instructions` finds no event), so those stay on `--vm oracle` |
| IP | the public IP changes if the VM is deallocated without a static address: update `host` in `tools/scripts/remote.py` (and `golden_diff.py`) |

Set-up, as done (the AWS recipe above with `azureuser`; ~15 min plus the golden copy):
1. `sudo apt-get install build-essential cmake pkg-config libssl-dev git python3 unzip xvfb mesa-utils libgl1-mesa-dri mesa-vulkan-drivers vulkan-tools vulkan-validationlayers libasound2-dev libudev-dev libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev linux-tools-common linux-tools-generic zstd rsync curl jq` (a fresh Azure image has no `cc`; without `vulkan-validationlayers` the 68 `render-vk` tests fail with "VK_LAYER_KHRONOS_validation is not available"; llvmpipe is the Vulkan device).
2. `git init ~/mc-rs; mkdir -p ~/mcwt/reports; git config --global user.name/user.email; git config --global --add safe.directory '*'`, then from the PC `remote.py sync HEAD --vm azure` (a 24 MB bundle) and `git checkout -f --detach <sha>` in `~/mc-rs`.
3. `tools/scripts/cloud_setup.sh -j 8` in `~/mc-rs`: Rust (the pinned version, clippy), sccache 0.18.0, Zulu 8 + 17, the reference jars (about 2 min).
4. Goldens (1137 entries, 50 GB): first the PC's `oracle/golden` streamed with `tar -C oracle/golden --exclude=region.tmp -cf - . | ssh -i ~/.ssh/mcrs-build_key.pem azureuser@20.3.145.205 'tar -C ~/mc-rs/oracle/golden -xf -'` (987 entries, 17234 files, 41,283,061,760 tar bytes on both sides; the .gz kept as they are; about 90 MB/s). Then **Oracle's Linux-captured copies** (also x86_64 AMD EPYC, not ARM) on top, because the PC (Windows) set is not enough for a Linux VM: 13 plain goldens differ between the PC and Oracle (`javamath`, `javamath2`, `math`, `worldcmds3`, `worldcrashfix`, `worldintegrated*`, `worldnaturalocelot`, `worldnightspawn`, `worldspawning`, `worldsquidriver`, `worldstormsoak.golden.gz`: Linux `Math.sin/cos` x87 results, see the D220 notes above; `oracle_cmds3` fails by 1 ulp on the PC's), the PC lacks 177 suites Oracle has, and 27 suites the PC holds plain (`worldboatride`, `worldviewdist3`, ...) have a different `.golden.gz` on Oracle (plain wins in `golden_paths`, so the stale plain files were moved to `~/golden-pc-plain-superseded`). Streamed as `ssh oracle 'tar -C ~/mc-rs/oracle/golden -cf - -T list' | ssh azure 'tar -C ~/mc-rs/oracle/golden -xf -'` (190 files, 14 GB), sha256 compared with Oracle's. Six suites exist only on the PC (`worldnetherpop49`, `worldseed37s`, `worldseed57s`, `worldvillagepop3/36/60`) and stay. The Zen 4 CPUs of the two VMs (9V74 / 9J14) give the same x87 results; a golden recaptured on Azure itself is the safe fallback.
5. Proof (2026-10-28, commit 06f024f6): `remote.py verify HEAD --vm azure` cold (empty sccache): **2104 s**: build 866 s, tests 1237 s wall, 8360 jobs both profiles; 8357 pass. The 3 failures are `world-studio` tests in the `checked` profile only (`builder::the_tab_draws_empty`, `curve_ui::the_graph_draws_and_changes_nothing_by_itself`, `profile::a_chart_draws_published_or_not_and_paused`: epaint "Dropped TexturesDelta with 1 unapplied deltas" panics under debug assertions; a test bug, not the VM). `remote.py test -k oracle_cmds3` 6 s warm; `remote.py clippy` OK; `preland.py --quick --vm azure` on a docs/tools-only change 59 s.

## GCP VM results (2026-10-15)

Capture (`cloud_setup.sh -j 24`, then `oracle.py -j 24`): setup finished about 00:20 UTC (VM boot 00:16). The capture ended at about 00:53 with `NON-DETERMINISTIC golden output: ['worldnaturaljockey.golden']`, so no `ALL-CAPTURED` marker. Re-running that suite alone (`oracle.py worldnaturaljockey`) was still non-deterministic. The `worldsoak` capture (5.8 GB, not part of the first run) finished at 01:57 and was determinism-checked. The VM's `cloud_setup.sh` ran with no Linux fix needed for setup.

Linux fix made on the VM only (not in git, not pushed): `crates/mc-core/examples/zbench.rs` had an unconditional `#[link(name = "kernel32")]`, which breaks the Linux link (`unable to find library -lkernel32`). `cpu()` is now `cfg(windows)`, and returns 0.0 on other platforms (scratch timing tool only). The other `kernel32` links (client, perf_probe) did not break the Linux build. Needs the same change in the local repo if the VM copy is to be the reference.

testpar (`tools/scripts/testpar.py`, 604 jobs, 40 workers):

| profile | passed | failed | build | wall (tests) | summed CPU |
|---|---|---|---|---|---|
| release (VM) | 586 | 18 | 16 s | 113 s | 3286 s |
| checked (VM) | 586 | 18 | 20 s | 102 s | 2637 s |
| release (local, last full run) | 604 | 0 | | | |

The same 18 fail in both profiles. The list and the reasons are in `docs/MUTANTS_VM.md` ("Failing oracle tests on the VM"). Not verified on the local machine yet: run `testpar -k` with those names on Windows to split them into VM-only and real failures.

Mutation sweep and soaks: see `docs/MUTANTS_VM.md`, section "GCP VM".

## D220 re-capture on GCP (2026-10-14/15)

- Source: commit 6c1eb3f (D220 probe). The VM snapshot for the first batches was 6c1eb3f; local main moved during the run, so batches 05-06 and the soak captures ran from 3ccc453 and 69862ddb. The only probe-side change in between is the added `ScenarioPlaceall` and `worldplaceall` suite, so the existing goldens are unaffected.
- Captured with `remote.py capture --vm gcp -j 8` in batches: 25 probe suites, 258 world suites, plus `worldsoak` (`-j 2`, single suite).
- Determinism: 284 of 285 deterministic. `worldnaturaljockey` was deterministic this time (it was not before D220). `worldstormsoak` is `NON-DETERMINISTIC` (exit 1); its golden was written but not accepted. `worldsoak` was deterministic (4.56 GB gz).
- Batch 01 first attempt died with `No space left on device` on the VM (disk at 95%); it was re-captured successfully after space returned. No other batch failed.
- Golden manifest: `~/golden-d220.sha256` on the VM, 322 entries (278 plain `*.golden`, 44 compressed `*.golden.gz`, hashed as-is, not decompressed). Total size 19 GB (`du -sh oracle/golden` = 26 GB including the non-tracked `region.tmp` and the manifests).
- Verify of 6c1eb3f (`remote.py verify 6c1eb3f --vm gcp`, report `~/mcwt/reports/verify-6c1eb3fc-gcp.{json,txt}`): VERIFY FAILED in 396 s. 10 failing tests (both profiles):
  - `mc-core/oracle_math::math_helper_matches_oracle` (checked, release)
  - `mc-jvm/oracle_strict_trig::strict_trig_matches_oracle` (checked, release)
  - `mc-server/oracle_cmds3::cmds3_matches_oracle` (checked, release): tick 71 entity 3245 field 3, 0.015064835706459008 vs 0.015064835706459006 (Linux math)
  - `mc-server/oracle_furnace::furnace_matches_oracle` (checked, release): stale golden
  - `mc-server/oracle_place::place_matches_oracle` (checked, release): "the dirt was placed", stale golden
  - No soak test failed.

## Arm (aarch64) checks

No Arm VM is kept. The float code (`mc_jvm::soft_math`, D-pending arm-float-parity) can be checked on an x86 VM with qemu-user:
`apt install qemu-user gcc-aarch64-linux-gnu libc6-dev-arm64-cross`, `rustup target add aarch64-unknown-linux-gnu`, then
`cargo test --release --target aarch64-unknown-linux-gnu -p mc-jvm` with `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`
and `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUNNER="qemu-aarch64 -L /usr/aarch64-linux-gnu"`.

## IBM VPC build VM `ibm` (2026-11-12): third heavy VM, temporary

| | |
|---|---|
| Machine | IBM Cloud VPC `mcrs-build`, Dallas 1 (us-south-1), bx2d-16x64: 16 vCPU, 62 GB RAM, 10 GB boot + 559 GB local NVMe (`/dev/vdb`, label `mcdata` on `/data`; `/home` and `/tmp` are bind mounts of it, fstab `nofail`) |
| Login | `ssh -i ~/.ssh/ibm_build ubuntu@174.37.175.82` (floating IP); `remote.py` name `ibm`. RETIRED 2026-11-19: out of `AUTO_VMS` and `GOLDENS_VMS`; explicit `--vm ibm` works until 2026-11-20 (`RETIRED_VMS`), then refuses |
| Cost | the user's $200 IBM credit (30-day expiry), about $0.85/h: the user or coordinator deletes the VM and its floating IP on 2026-11-20 (the code does not touch it). Then drop the `ibm` row and `RETIRED_VMS` from remote.py |
| Caution | a STOP from the console wipes the NVMe (a reboot keeps it): redo mkfs + mounts, the set-up and the goldens |

Set-up, as done: the Azure recipe (apt list + clang lld), `remote.py sync HEAD --vm ibm`, `cloud_setup.sh -j 16` (71 s); goldens rsync GCP -> IBM with a temporary key (removed from both sides afterwards), 1120 entries / 49 GB in 49 min. First runs: clippy cold OK; `-p mc-server -k oracle_cmds3` 2 passed (cold build 1883 s).

## Civo build VM `civo` (2026-11-19): second auto VM

| | |
|---|---|
| Machine | Civo instance `mcrs-build`, 16 vCPU, 29 GB RAM, Ubuntu 24.04, 73 GB root (`/dev/vda1`) + 296 GB data volume (`/dev/sda`, label `mcrsdata`, ext4, fstab `/data` `nofail,noatime`) |
| Login | `ssh -i ~/.ssh/civo_build ubuntu@212.2.243.132` (passwordless sudo, password SSH off); `remote.py` name `civo`: 1 heavy slot x 14 jobs, floor 40 GB, in `AUTO_VMS` and `GOLDENS_VMS` |
| Why 1 slot | 29 GB RAM: testpar keeps `RESERVE_MB` = 3 GB free, and two slots of cargo builds (2 x 8 rustc at 1.5-2 GB each, plus linkers) would come close to that. One slot of 14 jobs keeps all 16 vCPU busy |

Set-up, as done (every step on the VM unless noted):

1. `sudo apt-get install` the Azure list (build-essential cmake pkg-config libssl-dev git python3 unzip xvfb mesa-utils libgl1-mesa-dri mesa-vulkan-drivers vulkan-tools vulkan-validationlayers libasound2-dev libudev-dev libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev linux-tools-common linux-tools-generic zstd rsync curl jq) + clang lld.
2. **Big dirs on `/data` by bind mounts, not symlinks** (remote.py measures free disk with `df "$HOME"` and keeps sccache in `/tmp/mcwt-sccache`; with symlinks the 73 GB root would be read as the VM's disk): `rsync -aH /home/ /data/home/` (keeps `~/.ssh`), `mkdir /data/tmp; chmod 1777`, fstab `/data/home /home none bind,nofail,x-systemd.requires-mounts-for=/data 0 0` and the same for `/data/tmp /tmp`, `mount --bind` both, and a second ssh session checked before the first was closed. So `~/mc-rs`, `~/mcwt` (targets, snapshots, jobs) and the sccache dir all live on `/data` (same layout as the IBM VM).
3. `git config --global --add safe.directory '*'`, `git init ~/mc-rs`, `remote.py sync HEAD --vm civo`, `git checkout -f` the synced rev, `tools/scripts/cloud_setup.sh -j 16` (rustup + clippy in `tools/rust`, sccache 0.18, Azul Zulu 8 + 17 in `tools/jdk`, reference jars and mappings fetched from Mojang). `mkdir -p ~/mcwt/reports` (testpar's report file: `remote.py test` fails at its very end without it).
4. Goldens (1165 entries, 52.6 GB, all identical in name and size to GCP): streamed through the PC so no key is copied anywhere: `ssh gcp 'tar -C ~/mc-rs/oracle/golden --exclude=region.tmp -cf - .' | ssh civo 'tar -C ~/mc-rs/oracle/golden -xf -'` (about 28 MB/s). The set is GCP's (Linux captures; see the x87 note under Azure).
5. remote.py: `VMS["civo"]`, `AUTO_VMS = ("gcp", "civo")`, `GOLDENS_VMS` + civo, a `golden_diff.py` VMS row; `docs/ref/COMMANDS.md` VM list.

Caution: the root disk is small; keep nothing big outside `/data`. Never rebuild the instance without redoing steps 2-4.

## AWS build VM `aws` (2026-11-22): third auto VM, temporary

| | |
|---|---|
| Machine | AWS EC2 (c7i.2xlarge-class), us-east-2 Ohio, 8 vCPU, 15 GB RAM, 968 GB root disk (no separate data volume), Ubuntu 24.04 |
| Login | `ssh -i ~/.ssh/aws_build ubuntu@3.144.251.75`; `remote.py` name `aws`: 1 heavy slot x 6 jobs, floor 40 GB, in `AUTO_VMS` and `GOLDENS_VMS` |
| Lifetime | the user's credit, about 5 days to 2026-11-27. A bigger 32-vCPU type may replace it (same disk, maybe a new IP): change `host` (and `slots` / `jobs`) in `VMS["aws"]` and `golden_diff.py` only. Afterwards drop the row and the two list entries |
| Why 1 x 6 | 15 GB RAM: testpar keeps 3 GB free, 6 rustc jobs at 1.5-2 GB stay inside that |

Set-up, as done: the Civo steps 1, 3, 4, 5 (no step 2: the root disk is big): the apt list incl. clang lld, `git init ~/mc-rs`, `remote.py sync HEAD --vm aws`, `cloud_setup.sh -j 8`, `mkdir -p ~/mcwt/reports`; goldens streamed civo -> PC -> aws (`ssh civo 'nice tar ... -cf - .' | ssh aws 'tar ... -xf -'`, no key copied anywhere). The 1165-entry set is identical to Civo's. The cross build uses the same llvm-mingw that `cross_build.py` downloads on first use.

## Akamai build VM `akamai` (2026-11-23): last-resort auto overflow

| | |
|---|---|
| Machine | Akamai/Linode, 4 vCPU, 15 GB RAM + 8 GB swapfile (`vm.swappiness=10`), 161 GB root disk (no data volume), Ubuntu 24.04 |
| Login | `ssh -i ~/.ssh/akamai_build mcrs@172.232.171.164` (user `mcrs`, passwordless sudo; root login and password SSH off; ufw allows ssh only); `remote.py` name `akamai`: 1 heavy slot x 3 jobs, floor 10 GB (151 GB free minus 52 GB goldens leaves room for ONE 75 GB target dir only), weight 4, `small` class, in `AUTO_VMS` and `GOLDENS_VMS` |
| Auto order | `AUTO_TIER`: civo (0), ovh (0, since 2026-11-27), oracle (2), akamai (3). A higher tier is picked only when every qualifying VM of the lower tiers has its heavy slot taken; with all taken the queues are ranked by jobs per slot x `weight` (akamai is about 4x slower than civo). An overflow VM that holds a checkout's target dir yields to a free civo |

Set-up, as done: the Civo steps 1, 3, 4, 5 (no bind mounts: one disk), plus the user (`adduser mcrs`, the akamai_build PUBLIC key in `authorized_keys`, `/etc/ssh/sshd_config.d/00-mcrs.conf`), the 8 GB swapfile, the apt list incl. clang lld, `git init ~/mc-rs`, `remote.py sync HEAD --vm akamai`, `cloud_setup.sh -j 4` (80 s). . Goldens: VM-to-VM rsync pulled on akamai from `oracle` (idle; civo was too loaded: 3.5 MB/s under `ionice`, oracle gave 77 MB/s) with a temporary key pair, removed from both VMs afterwards. The cross build self-installs llvm-mingw on its first use.

## OVH build VM `ovh` (2026-11-23): second auto VM

| | |
|---|---|
| Machine | OVH instance, 32 vCPU, 61 GB RAM, Ubuntu 24.04, 400 GB root (`sda`) + 500 GB second disk (`sdb`, ext4, label `mcrsdata`, fstab `/data` by LABEL `nofail,noatime`; `/home` and `/tmp` are bind mounts of it, like civo) + 8 GB swapfile |
| Login | `ssh -i ~/.ssh/ovh_build ubuntu@40.160.15.198` (root login and password SSH off, ufw ssh-only); `remote.py` name `ovh`: `OVH_SLOTS` = 2 heavy slots x 8 jobs (12 until 2026-11-23), floor 40 GB, in `AUTO_VMS` (tier 0 since 2026-11-27, level with civo; it was tier 1) and `GOLDENS_VMS` |
| History | the first instance (16 vCPU, 135.148.170.55) was replaced by this one the same day after the user's resize; its host key changed and was removed from known_hosts |

Set-up: the Civo steps 1-5 with user `ubuntu`; goldens rsynced from oracle with a temporary key pair (removed again; 1165 entries, same names as civo). `OVH_SLOTS` is the one number to change if the VM is resized.

## Oracle as overflow (2026-11-23)

`oracle` (20 vCPU / 47 GB, 193 GB disk, floor 25 GB) is auto tier 2 (after civo and ovh, before akamai): 1 heavy slot x 10 jobs (was 2 x 10 and out of auto since 2026-11-12). Its disk is the limit (goldens 52 GB + sccache 14 GB); `remote.py gc --vm oracle` is lease-aware and found nothing idle to remove on 2026-11-23. The perf PMU jobs stay on it.

## Rust version (one pin, 2026-11-20)
The project compiles with ONE Rust version: `channel` in the repo's `rust-toolchain.toml` (now 1.99.1, minimal profile +
clippy). rustup honours that file for every cargo / rustc run in the repo, so `testpar`, `remote.py clippy` / `test`, the
cross builds (`cross_build.py`, `det_check.py`) and the VMs all use it. `cloud_setup.sh` installs exactly that version
(from the file, never `stable`, never `rustup update`); `tools/scripts/rust_pin.py` is the reader used by
`remote.py status`, which prints `rust: <vm>: rustc X (pin Y) OK` or a WARNING. A VM on another version (a clippy of a
newer Rust flags lints in untouched files and fails the preland) is fixed by `tools/scripts/cloud_setup.sh` on that VM.
To move the project to a new Rust: change `channel` in `rust-toolchain.toml` (one commit), then `cloud_setup.sh` on each VM.
