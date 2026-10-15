# Porting conventions, lessons, accepted deviations

Read before porting a slice. (From HANDOFF sections 3, 5, 6, 2026-10-15.)

### 3. Conventions for the Rust port

- **Port statement by statement.** Keep Java's evaluation order, `f32` vs `f64` promotion points
  (`int + float` is float!), left-to-right association, `wrapping_*` integer arithmetic, truncating `/`, and
  short-circuit order (it decides how many `Random` calls happen).
- **Never guess behaviour that isn't ported. Panic instead.**
  - `world.rs` has `REMOVABLE` / `PLACEABLE`: block ids whose callbacks (`beforeRemoved`, `onRemoved`,
    `onAdded`) are verified no-ops or ported. Extend them only after checking the class *and its
    superclasses* in `reference/src/server/net/minecraft/block/`.
  - Flag-1 neighbour updates, block entities and unloaded-chunk access also panic. On the server,
    `ServerChunkCache.forceLoad` is always true, so any such access generates the chunk; that isn't ported yet.
  - Panics are how the tests discovered vanilla behaviour such as sugar cane overwriting leaves and snow.
- **Keep vanilla bugs.** Document them in a doc comment and in DECISIONS (e.g. the gravel-patch loop that
  places sand, `getScheduledTicks`' asymmetric margin, chunk relocation that keeps the wrong position).
- Literal ports may trip clippy. Add module-level `#![allow(...)]` with a one-line reason; don't restructure
  the logic.
- Tests live in `crates/*/tests/oracle_*.rs` and read golden data via `mc_golden::load`. Both
  `cargo test --workspace` and `--release` must pass, and `cargo clippy --workspace --all-targets` must be
  clean.
### 5. Working loop and rules (from CLAUDE.md, with lessons learned)

- **Small slices.** Capture the oracle first, port, run the differential test, then run an adversarial
  reviewer subagent on the slice (ask it to attack evaluation order, int/float semantics, coverage gaps and
  whether the test could pass vacuously). Fix its findings. Update DECISIONS/FIDELITY/PROGRESS, then commit
  with a message saying what was verified and how.
- **Before every commit:** check `git status`. Never commit anything from `vendor-private/`, `reference/`,
  `oracle/golden/` or `oracle/build/`, or any `.jar`, `.class`, `.mca` or game asset.
- **Offline accounts only.** Never touch online authentication.
- **Practical tips on this Windows machine:**
  - Run `. tools/env.sh` in Git Bash before cargo.
  - Inline Python heredocs containing quotes, `<` or `>` often break the Bash tool's parsing; write edit scripts to
    the scratchpad with the Write tool and run `python -I file.py` (a Windows Python cannot see Git Bash's `/tmp`; use
    `C:/Users/...` scratchpad paths). Source files are CRLF in the working tree: patch scripts should read with
    `newline=''`, normalise to `
`, and write back with the original line ending (see git history of the scratchpad
    scripts in the session log).
  - The full check (`cargo clippy --workspace --all-targets`, `cargo test --workspace`, `--release`) takes ~15 minutes;
    run it in the background and wait for the notification. `oracle_ticks` alone is ~150 s in debug.
  - Long server captures can exceed a 10-minute tool timeout.
  - Mutation harnesses must call Git Bash by its full path (`shutil.which("bash")`; a bare `bash` from Python is WSL
    and fails silently) and count a kill only on `test result: FAILED` (D80).
  - Quick mutation check of a slice: copy the file, `sed` one constant/branch, run the one test, restore, expect FAILED;
    mutants that survive must be explained (equivalent, or branch not reached) in the DECISIONS entry.
  - A temporary `eprintln!("COV name")` per branch (removed afterwards) is the cheap way to prove which branches the
    oracle data reaches.
  - The user may have `mc-launcher.exe` running; don't kill their processes.
### 6. Accepted deviations and open notes

All documented in DECISIONS:
- **NaN sign** for infinite/NaN noise inputs (D16).
- **IntCache cross-thread race** in vanilla, not reproduced (D22).
- **`Math.sin/cos` JIT variance**; we use fdlibm (D29).
- **Entities:** chunks with an `Entities` list are refused until entities are ported (D24); block entities load (D57).
- **Probe limits (D57):** an unknown block entity id logs through `MinecraftServer.getInstance()` (null in the probe) and
  two chests at one position call `updateShape` through the probe's fake world, so neither is differential-tested.
- **`lowestHeight`, `precipitationHeight`, `recheckGap`:** not yet tracked (D26).
- **Per-biome persistent big-oak state:** modelled as a stateful `LargeOakTreeFeature`; the population driver
  must own one per biome for the generator's lifetime (D31).

## Working loop (every subsystem)
1. Pick one target (a class group, packet, generator, renderer pass).
2. Write or extend the oracle capture first (inputs -> recorded outputs from the original jar).
3. Implement our version.
4. Run the differential test; the diff must be empty (or an accepted, documented deviation).
5. Mutation-test the slice (`tools/scripts/mutgen.py` + `remote.py mutate`); a survivor is explained in the decision
   note or the oracle set-up is strengthened until it is caught.
6. Commit stating what was verified and how; land with `tools/scripts/land.py`.
