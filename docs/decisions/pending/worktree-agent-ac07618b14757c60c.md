## D-pending: Land-trivia tooling - sccache on the VMs, preland.py, one clippy definition, robust tests

**What.**
- sccache v0.18.0 is installed on the AWS and Oracle VMs (`~/mc-rs/tools/rust/sccache/sccache`, new step `sccache` in
  `cloud_setup.sh`, SHA-256 checked). The machinery existed since D189 (`tools/env.sh` and `testpar.cargo_env` set
  `RUSTC_WRAPPER` when the binary is there, cache `/tmp/mcwt-sccache`, 40 GB cap); the VMs simply never had the binary, so no
  remote job used a cache. Every `remote.py` job sources `env.sh`, so test / clippy / verify / perf / capture / mutate use it now.
  `remote.py sccache [--zero]` shows hits and size; `remote.py test|clippy --no-sccache` builds without it (for timing).
- `testpar.py --by-binary` (opt-in): with `-k` and no `-p` it builds only the integration test binaries whose name contains a
  `-k` pattern plus the lib/bin unit tests. The measurement showed that with a warm cache the first build of a fresh target
  is dominated by LINKING the ~500 integration test binaries, which sccache cannot cache.
- `verify.CLIPPY_PASSES` is the one definition of the clippy passes (default `--workspace --release --all-targets`; perf layer
  `--all-targets` with mc-server/perf-layer, client/perf-layer, client/vulkan). `remote.py clippy` ran only two of the three
  features before (no client/vulkan: the lint that failed a land) and `--tests` instead of `--all-targets`; it now runs exactly
  verify's passes, in its own snapshot dir (`<snap>-lint`) so it can run beside `remote.py test`.
- `tools/scripts/preland.py` (porter.md: required before reporting; last line `PRELAND OK` / `PRELAND FAILED: <reasons>`):
  clippy and tests on the VM at the same time; tests = crates touched by `git diff <merge-base main>` + untracked, plus all
  their dependents, plus any crate whose sources mention a changed non-source file (client/testdata -> launcher); Cargo.toml /
  Cargo.lock / rust-toolchain / .cargo select the whole workspace; changed scripts run their `test_*.py` (also via imports);
  np_triage check against a freshly generated NOT_PORTED (a stale committed table is only a note: land regenerates it).
- Tests made robust: the 3 in-process listener tests (crash_safety, skin_live, socket_forward) bind port 0 and read it back
  (`Listener::local_port`) instead of find-a-free-port-then-bind; five `check_*_export.py` scripts used fixed ports
  (25593-25599, 25610+, 25640), now `free_ports()`; wall-clock bounds loosened to hang detectors (crash_safety 10 s/4 s ->
  60 s/30 s, server_ping 5 s -> 30 s) or best-of-3 (particle void/explosion tests, server_relight init cost).

**Why.** Six lands failed on trivia, ~1 h each; and every agent's first remote build took 10-15 min.

**Alternatives.** A shared CARGO_TARGET_DIR (unsafe with concurrent builds); caching link output (not possible); making
`--by-binary` the default (changes which tests -k selects); dependents-only-on-data in preland (would miss API breaks, so all
dependents are tested, as the land does).

**Evidence.** AWS VM, other agents running (load 30-60 on 16 cores), `remote.py test -- --profile release -k oracle_breed`, fresh
target, `testpar` build time: no cache 432 s; first run with the empty cache 255 s; warm cache 243 s (242 Rust hits, 0 misses) -
the rest is linking 515 test binaries. `--by-binary` (13 binaries): warm 56 s, `--no-sccache` 113 s. `preland.py --quick` on a
branch touching client + mc-core + mc-server (every crate but render/server-manager): `PRELAND OK (np ok, python 5/5 ok, clippy ok,
tests ok) in 1295s` (2094 tests, build 248 s, tests 800 s wall); the edited tests also pass in the checked profile (34 passed).
Not under 15 min when the tests of the whole workspace are selected: the test run itself is 13 min. Still fixed-port-by-find-free: the child-process tests
(`mc_serve --port N` in crash_safety, skin_live, rcon_query, s4_startup) - mc_serve has no "port 0 and print it" mode.
