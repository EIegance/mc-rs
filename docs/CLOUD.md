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
   `tools/env.sh` find it). It uses the `rust-toolchain` file if there is one; today there is none, so it installs
   `stable` (override with `MCR_RUST_TOOLCHAIN`).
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

The timings are from the first cloud run (to fill). The sizes are the local Windows sizes.

| Step | Time | Disk |
|---|---|---|
| Rust (rustup, minimal profile, stable) | ? | ~1.4 GB locally (incl. registry + sccache binary) |
| Zulu 8 / Zulu 17 | ? | ~195 MB / ~300 MB |
| `fetch` (jars, libraries, legacy assets) | ? | ~280 MB (assets 257 MB; the probes do not need them) |
| `mappings`, `tools` | ? | ~4 MB |
| `remap` | ? | ~65 MB (`reference/jars`) |
| capture bowench + boltmix + thornsmm (`-j 4`, twice each) | ? | 214 MB goldens (69-74 MB each) + the reruns in `oracle/build` |
| `cargo test --release` of the 3 tests (cold build) | ? | several GB `target/` |
| D203 mutation run (55 mutants, `--recheck`) | ? | one target dir per worktree: up to ~11 GB each locally after many runs |

Mutation worktrees go to `<checkout>/../mcwt/w<N>` with `target<N>` next to them (`$MCR_WT` overrides). Reports go to
`<that dir>/reports/<list>-<timestamp>/`. The heavy-run lock slots are in `/tmp/mcwt-locks` (`MCR_LOCK_DIR`).
sccache is used only if `tools/rust/sccache/sccache` exists, with its cache in `/tmp/mcwt-sccache`.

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
