## D-pending: The gates report their own verdict (screens, verify, export)

**What.** Review 2.4 found three gates that could pass by being unread. Now:
- `screens.py diff` / `all` end with `SCREENS OK n/n` (exit 0) or `SCREENS FAILED k of n: <names>` (exit 1). A scene fails
  when a pixel differs above `--tol` (the `--tol` meaning is unchanged: per-channel), when its render or oracle file is
  missing, or when screendiff refuses it (size). `summary()` is the one place the verdict is made; `test_screens.py` covers it.
- The four `outlinedump` scenes (outline_b1a, outline_b1b, outline_gridA, outline_gridB) are compared, not skipped. The
  client's `outline dump: N blocks, B different` line (rust.log) must have N equal to the block count of the original's
  outline.txt and B = 0. `outline note` lines (blocks the random ticks changed, or blocks that keep earlier bounds) are
  counted and printed but do not fail; today they are 1, 0, 27 and 8 notes.
- `verify.py --perf-layer` (off by default): testpar `--profile release --features mc-server/perf-layer,client/perf-layer`
  in its own target dir, then clippy `--all-targets` with the same features. `verify.py --export`: builds the snapshot's
  mc_serve and runs `check_world_export.py --exe <it>`. Passes run in order and each runs only when the ones before are
  green; `VERIFY OK` only if every requested pass is green. `remote.py verify` forwards both flags.

**Why.** "140 / 140" depended on someone reading the output; the outline scenes were never compared; the perf layer and the
export purity check were not part of any gate.

**Alternatives.** A per-scene `--max-mismatch` percentage (rejected: the gate is exact, 0 pixels, as before). Counting
notes as failures (rejected for now: the 36 notes on the grid scenes are the accepted "not comparable" cases; the
coordinator may tighten this once the random-tick cases are understood).

**Evidence.** `test_screens.py`: 12 tests pass (summary exit codes and line, outline pass / count / difference / missing
summary / crash, missing files). The four real outline logs from the main checkout compare `SCREENS OK 4/4`.
`verify.py --help` and `remote.py verify --help` print without running the suite. No full verify was run (PC busy).
