---
name: mutate
description: Mutation-test a committed slice of the Minecraft Rust port in parallel worktrees and triage survivors. Use after a slice is committed, or to re-check old survivors.
---

# Mutation testing a slice

1. Generate the mutants file mechanically (no tokens):
   `python -I tools/scripts/mutgen.py <rev> -o tests/mutants/D<n>_<name>.py --max <profile: 20 / 30 / 40>`
   (comparisons, `&&`/`||`, literals +1, `+`/`-`, booleans, `!`, deleted calls on the slice's added lines). Per the
   profile, a `triage` review drops equivalent ones and adds what the generator cannot make (swapped calls, a
   different Random, a missing event). Format: `MUTS = [(path, old, new), ...]`, each `old` unique in its file.
2. Run in the background (it resets `U:/mcwt/w0..` to HEAD, so commit first):
   ```bash
   python -I tools/scripts/mutate.py tests/mutants/D110_breed.py --test mc-server/oracle_breed -n 4
   ```
   Two mutation runs at once: give the second `--base 4` (worktrees w4..; each worktree is locked while in use, so a
   busy number is skipped). `--testpar "-p mc-server"` runs every mc-server test per mutant in parallel with
   fail-fast (for code many suites exercise). Runs at below-normal CPU priority, so a porter's builds stay fast.
   `--recheck` re-runs every SURVIVED mutant once; a changed verdict is reported as FLAKY.
   Report: a directory `U:/mcwt/reports/<name>-<timestamp>/` (printed at the start and end): `results.txt` (one line
   per mutant with the crates it rebuilt; the last line is the summary) and `m<idx>.log` per mutant. A mutant whose
   build did not recompile its crate is STALE-BUILD: no verdict, investigate before triage.
3. Survivors (delegate the first pass to `triage`): classify each as *unreachable in the scenario*, *not observable
   on the server*, *equivalent*, or *a real gap*. Real gaps: strengthen the probe scenario (new events, a second
   variant) until killed. Write the rest into the slice's D-entry in `docs/DECISIONS.md` in one sentence each.
