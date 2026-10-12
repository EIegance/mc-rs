---
name: verify
description: Verify a commit of the Minecraft Rust port on a snapshot worktree - all tests in parallel for the checked and release profiles plus clippy - without blocking the main tree. Use before pushing / after committing a slice, or when asked to run the full test suite.
---

# Verify a commit (non-blocking)

```bash
python -I tools/scripts/verify.py [REV]        # default HEAD
```
Run it with `run_in_background: true`; keep working meanwhile. It:
1. resets the worktree `U:/mcwt/verify` to REV (goldens and vendor-private linked from the main tree);
2. builds the tests for profiles `checked` (release speed, overflow checks and debug assertions on - replaces the
   old 45-minute debug run) and `release`, in its own target dir `U:/mcwt/target-verify` (incremental);
3. runs every test as its own process on all cores, longest first (`tools/scripts/testpar.py`);
4. runs clippy with `-D warnings`.

The last output line is `VERIFY OK <rev>` or `VERIFY FAILED <rev>`; failures print the tail of each failing test's
log (full logs under `U:/mcwt/target-verify/testpar/<profile>/`). Report JSON: `U:/mcwt/reports/verify-<rev>.json`.

While iterating on one test in the main tree use the runner directly (seconds, not minutes):
```bash
python -I tools/scripts/testpar.py --profile release -k oracle_breed -k oracle_tempt
```
