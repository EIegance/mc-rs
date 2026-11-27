# Build and run

Part of the project handbook (`docs/handbook/README.md`). Checked against the code and docs at commit `ed83f181a`
(2026-11-27). Command reference with every flag: `docs/ref/COMMANDS.md` (partly stale on VM names: it still calls `gcp`
the default; the code's default is `civo`). Script internals: [crates/tooling-and-oracle.md](crates/tooling-and-oracle.md).

This file is written so that someone **without** the current cloud VMs can rebuild everything with **one Linux box and
one Windows PC** (section 9). Each step says whether it is required or optional.

## 1. What you need

| Thing | Required? | Where it comes from | Notes |
|---|---|---|---|
| A Windows 10/11 x64 PC with a Vulkan GPU | yes (to play, screenshots, packaging) | - | The game, launcher, Manager and Studio are Windows programs. OpenGL works too, as the fallback renderer. |
| A Linux x86_64 box (Ubuntu 24.04 was used) | strongly recommended | any VPS or a spare PC | Runs cargo tests, clippy, the cross build of the Windows programs, captures. x86_64 matters: goldens captured on aarch64 differ (`docs/CLOUD.md` "Arm"). |
| Python 3.10+ | yes | python.org / apt | Always run tools as `python -I ...` (isolated mode, a project rule). The Windows scripts were run with `C:\python313\python.exe`. |
| Rust, the pinned version | yes | rustup | `rust-toolchain.toml`: `channel = "1.99.1"`, profile minimal + clippy. rustup reads it for every cargo call in the repo. Never `rustup update` to "stable": a different clippy flags new lints and fails prelands. |
| Your own Minecraft 1.6.4 `client.jar` (+ `1.6.4.json`), and `server.jar` for the oracle | yes | `python -I tools/scripts/setup_reference.py fetch` downloads them from Mojang's own servers into `vendor-private/1.6.4/`, or copy your own | The client reads textures, sounds and language files from the jar at run time; nothing from Mojang is ever in the repo or on a VM except what the oracle needs. |
| JDK 8 (Azul Zulu 8.0.504) in `tools/jdk/zulu8` | only for the oracle, `run_reference.py` and screenshot captures | `tools/scripts/cloud_setup.sh` (Linux) installs it; on Windows unpack a Zulu 8 there | The original game must run on Java 8 (decision D3). |
| Java 17+ (`java` on PATH or `MCR_TOOL_JAVA`) | only for reference-build tools | any JDK 17 | Used by the remapper / decompiler stages. |
| A C toolchain | yes | MSVC Build Tools on Windows (native builds); `build-essential clang lld` on Linux | Some crates build C code: zlib, mimalloc, `vorbis_rs` in `disc-audio`. |
| llvm-mingw (UCRT) on the Linux box | for cross-building the Windows programs | `cross_build.py` downloads release 20241119 into `~/llvm-mingw` on first use | No Microsoft SDK needed on Linux. |
| sccache | optional | `cloud_setup.sh` installs 0.18 on Linux; `tools/rust/sccache/sccache.exe` on Windows | `tools/env.sh` / `tools/env.ps1` turn it on when present (`MCR_NO_SCCACHE=1` disables). |
| The update-signing key | optional (only to publish updates others accept) | the owner's `%APPDATA%\mc-rs\update-signing.key` | See section 7.3. Never in the repo. |
| Modern-jar assets for the backports | optional (packaging) | `tools/scripts/backport_assets.py` | See [crates/media-and-content.md](crates/media-and-content.md). |

Project-local toolchains: `tools/rust/` (rustup + cargo homes), `tools/jdk/` (Zulu 8 / 17) and `tools/bin/` are
gitignored. For a shell: `. tools/env.sh` (bash) or `. .\tools\env.ps1` (PowerShell). They set `RUSTUP_HOME`,
`CARGO_HOME`, `JAVA_HOME`, `PATH` and `RUSTC_WRAPPER` (sccache). Installing rustup system-wide also works; the pin in
`rust-toolchain.toml` still applies.

## 2. First checkout

```
git clone <the private repo> mc-rs && cd mc-rs
python -I tools/scripts/setup_reference.py fetch          # your 1.6.4 jars + libraries + legacy assets -> vendor-private/1.6.4/
```

`setup_reference.py` has more stages (`fetch mappings tools remap decompile compile verify`, plus `diffpatches`,
`acceptverify`). Only `fetch` is needed to play and to build. `mappings tools remap` are needed for oracle probes
(they compile against remapped "named" jars). `decompile compile verify` build the read-only decompiled reference in
`reference/` (gitignored, never copied from into the handbook or committed); porters read it to port vanilla code.
Details: [crates/tooling-and-oracle.md](crates/tooling-and-oracle.md) section 3.4.

## 3. Building

### 3.1 Profiles and features (root `Cargo.toml`)

| Profile | Used for |
|---|---|
| `dev` | rarely; overflow checks ON (Java int arithmetic must be explicit `wrapping_*`) |
| `release` | tests, preland, verify, screenshots, development runs. `debug = 1`, overflow checks off |
| `checked` | release speed with overflow checks + debug assertions (D111); the second test profile of `testpar.py` / `verify.py` |
| `dist` | player builds only: release + thin LTO + one codegen unit; PGO when `vendor-private/pgo/mc.profdata` exists |

Shipped features (`tools/scripts/cross_build.py` `FEATURES`): `mc-server/perf-layer`, `client/perf-layer`,
`client/vulkan`, `mc-server/mimalloc`, `client/mimalloc`. **A plain `cargo build -p client` has no Vulkan**: the
`client/vulkan` feature is off by default, and such a client falls back to OpenGL with a notice. `perf-layer` is the
lossless performance layer (worker-thread precomputation committed in vanilla order, `docs/PERF.md`).

Shipped packages (`cross_build.py` `PACKAGES`): `client` (`mc-client.exe`), `launcher` (`mc-launcher.exe`), `mc-server`
(`mc_serve.exe`), `server-manager` (`mc-server-manager.exe`), `world-studio` (`mc-world-studio.exe`), `installer`
(`mc-installer.exe`). Linux: static musl `mc_serve` and `mc-agent` (`LINUX_FEATURES`: perf-layer + mimalloc).

### 3.2 Native build on Windows (simplest; the owner's PC never did this after 2026-11-06)

```
. .\tools\env.ps1
cargo build --release -p client --features perf-layer,vulkan,mimalloc     # target\release\mc-client.exe
cargo build --release -p mc-server --features perf-layer,mimalloc         # target\release\mc_serve.exe
cargo build --release -p launcher                                         # target\release\mc-launcher.exe
cargo build --release -p server-manager                                   # target\release\mc-server-manager.exe
cargo build --release -p world-studio                                     # target\release\mc-world-studio.exe
```

This needs MSVC Build Tools. It works but takes many CPU minutes; the owner's rule was "my PC is for GPU tasks only", so
the project moved all compiling to Linux. `package_personal.py --local-build` is the MSVC packaging path.

### 3.3 Cross build on Linux (the normal path)

```
python -I tools/scripts/cross_build.py [--vm NAME] [--rev REV] [--fast] [--keep-debug] [--no-pgo] [--only client]
```

Run from the Windows PC: it syncs the commit to the VM (`remote.py sync`), builds `x86_64-pc-windows-gnullvm` with
llvm-mingw in the `dist` profile (`--fast` = release), strips DWARF, refuses a program that imports a MinGW runtime DLL or
`msvcrt.dll` (the plain `-gnu` target was ~35 % slower in the renderers), writes `SHA256SUMS` and `CROSS_BUILD.txt`
(commit, dirty flag, VERSION, features), builds the static Linux `mc_serve` / `mc-agent`, and fetches everything to
`target/cross/<profile>/`. 3-5 minutes on 16 vCPU with a warm cache. Icons: `build-support/icon.rs` embeds the owner's
PNGs from `.gib/icons` (own art, gitignored); `--no-icons` builds without them.

Without the PC in the loop you can run the same cargo command on the Linux box by hand:
`cargo build --profile dist --target x86_64-pc-windows-gnullvm -p client -p launcher -p mc-server -p server-manager
-p world-studio -p installer --features <FEATURES>` with llvm-mingw on PATH and
`CFLAGS_x86_64_pc_windows_gnullvm=-DUNALIGNED_OK` (the script's exact environment is in `cross_build.py`; this manual
form is unverified).

### 3.4 PGO (optional)

`cross_build.py --pgo-gen` builds instrumented client + server; `python -I tools/scripts/pgo_collect.py run` plays bench
scenes on the PC, `pgo_collect.py merge` merges on the VM into `vendor-private/pgo/mc.profdata` (never in git). Gain
measured 2026-11-13: about -8 % server worldgen tick, -16 % client CPU in the farm scene. Without the file the build is
simply not PGO-optimised.

## 4. Running the programs

### 4.1 Client

```
target\release\mc-client.exe --jar vendor-private\1.6.4\client.jar --gameDir run\sandbox --user
play.bat [args]                                  # same jar and game folder run\sandbox, but it adds no --user (pass it yourself)
```

`--jar` is required (the user's own jar). Other flags: `--username NAME` (offline identity), `--width/--height`,
`--connect HOST:PORT`, `--integrated [DIR]`, `--user` (a window for a human: takes focus; without it a test window stays in
the background and never steals focus). Single player runs an **integrated server** thread inside the client process.
Scripted / test modes: `--screenshot out.png --frames N`, `--scene FILE`, `--menu FILE`, `--do "steps"`. Settings live in
`<gameDir>/rust-extensions.txt` (shared with the launcher) and vanilla's `options.txt`. Every client setting also reads an
env override `MC_OPT_<KEY>`. Full list: [crates/client-and-render.md](crates/client-and-render.md) sections 7 (settings) and 8 (entry points, flags).

### 4.2 Dedicated server

```
target\release\mc_serve.exe --world DIR --port 25565 --seed 1          # loopback only by default
target\release\mc_serve.exe --world DIR --host 0.0.0.0                 # LAN / internet
```

Flags: `--world`, `--host` (default `127.0.0.1` or the `server-ip` property, so no firewall prompt), `--port`, `--seed` (new world), `--view`,
`--simulation-distance`, `--max`, `--motd`, `--spawn-protection`, `--no-monsters`, `--allow-flight`, `--op NAME`, `--files DIR` (where `server.properties`, ops, bans live; default
the cwd), `--jar FILE` (English console text), `--managed` (used by the Server Manager). Maintenance:
`--upgrade-world DIR [--preset ID] [--range tall|MIN:MAX]`, `--art-scan DIR`. Console: every vanilla command plus `stop`,
`save-all`. `online-mode=true` is refused (offline accounts only). Details:
[crates/server-and-net.md](crates/server-and-net.md) section 8; hosting for friends: `docs/HOSTING.md`,
`docs/guides/SERVER-GUIDE.md`, Linux: `docs/guides/LINUX-SERVER.md`.

### 4.3 Launcher, Server Manager, World Studio, installer

- `mc-launcher.exe`: offline profiles, settings pages (the same registry as the game), starts the client. It does not
  start the Rust dedicated server (that is the Manager's or `host-server.bat`'s job).
  [crates/launcher-installer-update.md](crates/launcher-installer-update.md).
- `mc-server-manager.exe`: local server profiles, console, properties and extension editors, worlds, the Linux remote
  host tab. [crates/hosting-and-remote.md](crates/hosting-and-remote.md).
- `mc-world-studio.exe`: world generation editor with seed map and 3D preview, live link to a running server.
  [crates/worldgen-and-studio.md](crates/worldgen-and-studio.md), `docs/extensions/worldgen/QUICKSTART.md`.
- `mc-installer.exe`: the "Minecraft 1.6.4 RS" setup (offline or web mode).
- Linux agent: `mc-agent install` / `pair` / `status` on the Linux box; pair it from the Manager.

### 4.4 The original game (reference)

```
python -I tools/scripts/run_reference.py server --variant original --nogui          # forces online-mode=false
python -I tools/scripts/run_reference.py client --variant original --username NAME [--server localhost:25565]
```

Variants: `original` (Mojang's jar), `named` (remapped), `recompiled` (the decompiled reference). Useful to compare
behaviour by hand; the oracle does it automatically.

## 5. Tests

### 5.1 Plain cargo

```
cargo test -p mc-settings --release
cargo test -p mc-core --release --test oracle_ticks redstone       # one integration test binary, filtered
cargo test -p launcher -- --include-ignored                         # launcher incl. live server start/stop
```

About 3 200 Rust tests in mc-core alone. Many tests in `mc-core`, `mc-server`, `mc-net`, `mc-jvm` and `client` are
**differential**: they read `oracle/golden/*.golden` and fail with "cannot read golden file" / "N golden file(s) are
missing" when you have not captured them. Crates with no golden readers (settings, update, remote, host, agent, voice,
lod, content, worldgen-config, studio, launcher ...) test with no setup.

### 5.2 The project's runners

| Command | What | Where |
|---|---|---|
| `python -I tools/scripts/testpar.py [--profile release] [-p CRATE] [-k SUBSTR]` | builds the test binaries once, runs each test as its own process in parallel, longest first, memory-aware | any machine; both profiles = the whole suite |
| `python -I tools/scripts/remote.py test --summary -- --profile release -p CRATE` | the same, on a VM, on your current (even uncommitted) work | the VMs |
| `python -I tools/scripts/remote.py clippy --one-pass -p CRATE` | clippy with the shipped features, `-D warnings` | the VMs |
| `python -I tools/scripts/preland.py --quick --vm auto` | **the agent's check before reporting**: clippy + tests of touched crates and dependents + python tests + not-ported check + a 3x flake gate on new/changed tests; last line `PRELAND OK` / `PRELAND FAILED`. A pass on a clean committed tree writes a stamp `U:/mcwt/reports/preland-ok/<tree hash>.txt` | VMs (or `--local` on a PC) |
| `python -I tools/scripts/verify.py [REV] [--perf-layer] [--export]` | snapshot worktree, both profiles, clippy; `VERIFY OK <rev>` | any; `remote.py verify` on a VM |
| `python -I tools/scripts/land.py BRANCH...` | merge to main + check (skipped with a stamp) + push; one line `LANDED ...` / `LAND FAILED at ...` | the main checkout on the PC |
| `python -I tools/scripts/land.py --full` | the build gate: verify of the shipped build on a VM + one screenshot pass on the PC GPU (~70 min) | PC + VM |
| `python -I tools/scripts/screens.py all [SCENE ...]` | screenshot oracle: renders the Rust client on each scene and diffs it with the original's capture (exact pixels); `SCREENS OK n/n` | the PC (needs a GPU and JDK 8 for captures) |

Logs go to `U:/mcwt/reports/` on the owner's PC (`MCR_WT` overrides the `U:/mcwt` root; elsewhere `<repo parent>/mcwt`).

### 5.3 Goldens (oracle recordings)

```
python -I tools/scripts/oracle.py -j 8 worldtempt worldbreed      # some world suites
python -I tools/scripts/oracle.py                                  # everything: client probe suites + every world suite
```

Each suite runs the **original** jar headlessly twice and must produce identical bytes. The full set is about 1 165 files,
52 GB; it lived only on the Linux VMs (the owner's PC had a partial copy, mirrored to `D:/mc-golden-backup`). On a new
Linux box: `tools/scripts/cloud_setup.sh -j N` then `oracle.py -j N` (hours for the full set; unverified exact time), or
stream an existing set over ssh (`tar ... | ssh ... tar -x`, `docs/CLOUD.md` "Civo" step 4). Goldens are Mojang-derived:
never commit or publish them. Screenshot goldens: `python -I tools/scripts/screens.py oracle [-j N]` on the Windows PC.

## 6. Versions and builds

- `VERSION` (repo root) is the version of the **next** build: `0.MINOR.PATCH` (now `0.7.24`). MINOR = a milestone /
  playtest cycle, PATCH = each build handed to the owner. The packager appends a row to `docs/BUILDS.md` and bumps PATCH
  (uncommitted; the coordinator commits it). A new milestone: edit `VERSION` to `0.N+1.0` by hand. 1.0 was planned as
  "parity + the first mod system".
- `COMPAT` (`crates/mc-update/src/lib.rs`, now 56) is the compatibility level of our own client/server pair: bump it
  when a client must learn something new to understand a server (new block/item/entity ids, a new packet meaning). It
  only drives the update offer and the fallback substitution; nobody is kicked. See [ARCHITECTURE.md](ARCHITECTURE.md).
- Protocol 78 (vanilla) stays the handshake number.

## 7. Packaging a build for the owner

### 7.1 The sequence

```
python -I tools/scripts/land.py --full                  # the gate: verify + screenshots on the current main (~70 min)
python -I tools/scripts/package_personal.py [--highlights "..."] [--no-bump]
git add VERSION docs/BUILDS.md && git commit -m "build: 0.7.N"
```

`tools/build-test.bat` = `package_personal.py --no-bump` for a quick test build (the owner ran it themselves).
`package_friend.py` makes the older Mojang-free "portable" zip; the owner's real builds are always `package_personal.py`
("build in dist" means this).

### 7.2 What `package_personal.py` does

1. Refuses (exit 2) when the legacy sound folder or the backport assets are missing (a suite update deletes files the
   new manifest lacks from every install). `--allow-missing-assets` for throw-away builds.
2. Cross build on the VM (or `--no-build`: the last fetched build, which must be of HEAD, clean and the same VERSION).
3. Smoke test (`package_smoke.py`): the packed client opens a world on Vulkan, `mc_serve` starts and a client joins.
   Failure = exit 4, nothing packed.
4. Signed client update bundle `dist/update-<version>-<commit8>.mcu`; Linux server bundle `.mcl` and `mc-agent`.
5. The zip `dist/mc164-rust-personal-v<version>-<commit8>.zip` (top folder `MC-RS/`): the exes, the owner's own
   `client.jar` and `1.6.4.json`, sound assets, backport assets, `play.bat`, `host-server.bat`, README, guides.
   **Personal use only** (it contains Mojang files).
6. The signed suite folder `dist/suite-<version>-<commit8>/` and the installers
   `dist/Minecraft-1.6.4-RS-Setup-<version>.exe` (offline) and `...-WebSetup-<version>.exe`.
7. Row in `docs/BUILDS.md`, PATCH bump. Exit 3 if any signing step failed.

Publishing: the Server Manager's build host serves suite delta updates (the owner used `minecraft.boak.website`; plain
HTTP on port 25580). [crates/launcher-installer-update.md](crates/launcher-installer-update.md).

### 7.3 Signing keys (you probably do not have them)

- Private key: 32-byte seed as hex in `%APPDATA%\mc-rs\update-signing.key` (Linux: `~/.config/mc-rs/`). Not in the repo,
  no env var. Public key: `crates/mc-update/update_pubkey.txt` (committed, baked into every build).
- Without the private key everything builds, runs and accepts the owner's signed updates, but you cannot publish updates:
  `package_personal.py` writes the zip, skips `.mcu`, suite and installers, and exits 3.
- Your own update line: `python -I tools/scripts/update_sign.py keygen`, put the printed public key into
  `update_pubkey.txt`, commit, rebuild. Every install made with the old key must then be reinstalled by hand once.

## 8. The VMs and `remote.py`

`tools/scripts/remote.py` sends heavy jobs to Linux machines over ssh. The repo lives at `~/mc-rs` on each VM (fed from
git bundles, no GitHub access needed there); snapshots, target dirs, job logs and leases live in `~/mcwt`. Jobs run
detached, so a dropped ssh does not kill them (`remote.py attach JOBID`).

| VM name (`VMS` row) | Machine (as of 2026-11-27) | Role |
|---|---|---|
| `civo` | 16 vCPU / 29 GB, Ubuntu 24.04, 296 GB `/data` | `DEFAULT_VM`, auto tier 0, full goldens |
| `ovh` | 32 vCPU / 61 GB, 400 + 500 GB, paid from a credit | auto tier 1 (`OVH_SLOTS` 2 heavy slots) |
| `oracle` | Oracle Cloud 20 vCPU / 47 GB, 193 GB | auto tier 2; the only VM with a perf PMU (`remote.py perf`, instruction counts) |
| `akamai` | Linode 4 vCPU / 15 GB | auto tier 3, small jobs |
| `gcp`, `aws`, `azure`, `ibm` | gone (credit limits, suspended account, trials) | historical rows |

These machines were rented on credits and trials and **may not exist when you read this**. Logins use per-VM ssh keys
in the owner's `~/.ssh/` (names like `civo_build`); keys are never in the repo. Each `VMS` row in `remote.py` has
`user`, `host`, `key`, `slots`, `jobs`, `floor_gb` (and optional `weight`, `small`).

Main subcommands: `sync`, `test`, `clippy`, `verify`, `capture`, `mutate`, `perf`, `status`, `gc`, `clean-merged`,
`sccache`, `attach`. `--vm auto` (the default for test and clippy) picks a VM by tier, free heavy slot, warm target dir
and disk. Agents always use `auto`. The disk budget (leases, lean targets, the GC): `docs/ref/VM-DISK.md`.

### 8.1 Adding a VM

1. Ubuntu 24.04 x86_64. Install: `build-essential cmake pkg-config libssl-dev git python3 unzip xvfb mesa-utils
   libgl1-mesa-dri mesa-vulkan-drivers vulkan-tools libasound2-dev libudev-dev libx11-dev libx11-xcb-dev libxcb1-dev
   libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcursor-dev libxi-dev libxrandr-dev libgl1-mesa-dev
   linux-tools-common linux-tools-generic zstd rsync curl jq clang lld` (`docs/CLOUD.md` "Civo" step 1).
2. A second data disk: bind-mount `/data/home` on `/home` and `/data/tmp` on `/tmp` (not symlinks: `remote.py` measures
   `df $HOME`).
3. `git config --global --add safe.directory '*'`, `git init ~/mc-rs`, then from the PC `remote.py sync HEAD --vm NEW`,
   on the VM `git checkout -f <rev>`, `tools/scripts/cloud_setup.sh -j <cores>`, `mkdir -p ~/mcwt/reports`.
4. Goldens: capture (`oracle.py`) or stream from another machine.
5. Add the `VMS` row and the name to `AUTO_VMS`, `AUTO_TIER`, `GOLDENS_VMS` in `remote.py` (and the VM table of
   `golden_diff.py`); `remote.py status --vm NEW` checks disk, goldens and the Rust pin.

## 9. One Linux box and one Windows PC (no cloud)

The minimal setup that rebuilds and verifies everything:

**Linux box** (x86_64, >= 16 GB RAM, >= 250 GB disk for goldens + targets; more cores = faster):
1. Section 8.1 steps 1-3, naming it e.g. `linux` in a new `VMS` row with your user, host and ssh key path; make it the
   only entry of `AUTO_VMS` / `GOLDENS_VMS` and set `DEFAULT_VM = "linux"` in `remote.py`.
2. Capture the goldens once: `oracle.py -j <cores/2>` (needs `setup_reference.py fetch mappings tools remap`; cloud_setup
   does it). Optional if you only work on crates without golden tests.
3. Now `remote.py test|clippy|verify`, `preland.py`, `land.py` and `cross_build.py` work as documented.

**Windows PC** (a Vulkan GPU; Python 3.10+; Git; the repo checked out; `vendor-private/1.6.4/` filled by `fetch`;
`tools/jdk/zulu8` for screenshot captures):
1. Play / test: `cross_build.py --vm linux`, then run the exes from `target/cross/dist/` (or native MSVC builds, 3.2).
2. Screenshot oracle: `screens.py oracle` once (captures the original client's frames into `oracle/golden/screens/`),
   then `screens.py all` or `land.py --full`.
3. Package: `package_personal.py --vm linux`.

**Only one Windows PC, no Linux:** native MSVC builds and `testpar.py` on the PC work (`preland.py --local`,
`land.py --local`, `MCR_LOCAL=1`); goldens captured on Windows are fine for that PC. Slower, and the owner avoided it to
keep the PC free for play.

**What is optional:** the cloud VMs, sccache, PGO, the nightly gate (`nightly.py` on a VM at 09:00 UTC), mutation runs
(`mutate.py`), coverage (`coverage.py`), perf PMU benches (need a VM with `perf_event_open`), the backport assets
(packaging refuses without them unless `--allow-missing-assets`), the update-signing key (you cannot publish updates),
the owner's icons in `.gib/` (`--no-icons`).

**Paths that are the owner's machine** (change them or set the env var): `U:/mcwt` (worktrees, reports, locks; `MCR_WT`),
`D:/mc-offload` (scratch, big temp files), `D:/mc-golden-backup`, `C:\python313\python.exe` in `tools/build-test.bat`.

## 10. PC safety rules for scripts

Every game process a script starts on the PC goes through `tools/scripts/bgproc.py` / `pc_gate.py`: at most 3 sessions
(`MCR_PC_GAME_SLOTS`), below-normal priority, half the cores, low power (EcoQoS, 4 cores, 30 fps in the background) by
default; benchmarks are exclusive and frame-time benches must run `--full-power` (`MCR_PC_FULL_POWER=1`). Test windows
never take focus. `MCR_PC_GATE=0` turns it off (off Windows it is off by default). Never delete a worktree with a
recursive delete before removing its junctions (`worktree.py` / `clean_worktrees.py`): one forced remove once wiped the
shared goldens through a junction.
