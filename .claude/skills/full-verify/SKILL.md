---
name: full-verify
description: Coordinator only - verify a commit of the Minecraft Rust port on a VM snapshot (all tests for the checked and release profiles plus clippy). Agents never run this; they use preland.py --quick.
---

Coordinator only; agents never run this and nothing here runs cargo on the user's PC (user 2026-10-28).

```bash
python -I tools/scripts/remote.py verify [REV] [--perf-layer] [--export]   # --vm auto picks a VM; run_in_background
python -I tools/scripts/land.py --full <branch>                            # the land with the whole verify + screenshots
python -I tools/scripts/remote.py nightly                                  # newest nightly full-gate report
```
`remote.py verify` syncs REV to a VM snapshot, builds the tests for `checked` (release speed + overflow checks + debug assertions)
and `release`, runs every test in parallel (`testpar.py`), then clippy `-D warnings`. Last line: `VERIFY OK <rev>` / `VERIFY FAILED
<rev>`; failures print the tail of each failing log; report JSON `U:/mcwt/reports/verify-<rev>.json`. Never run it from a worktree (it
shares one VM dir with the coordinator's land); iterate on one test with `remote.py test --summary -- --profile release -k <test>`.
Before a user build use `land.py --full` (docs/ref/WORKFLOW.md "Builds").
