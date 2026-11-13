---
name: mutate
description: Mutation-test a committed slice of the Minecraft Rust port in parallel worktrees and triage survivors. Use after a slice is committed, or to re-check old survivors.
---

# Mutation testing a slice

1. Generate the mutants file mechanically (no tokens):
   `python -I tools/scripts/mutgen.py <rev> -o tests/mutants/D<n>_<name>.py --max 40`
   (comparisons, `&&`/`||`, literals +1, `+`/`-`, booleans, `!`, deleted calls on the slice's added lines). Optionally a `triage` review drops equivalent ones and adds what the generator cannot make (swapped calls, a
   different Random, a missing event). Format: `MUTS = [(path, old, new), ...]`, each `old` unique in its file.
2. Run on a VM in the background, from the committed branch (it syncs HEAD; `mutate.py` refuses to run on Windows, so never run it
   locally, not even an ad-hoc patch-and-rerun script):
   ```bash
   python -I tools/scripts/remote.py mutate tests/mutants/D110_breed.py --test mc-server/oracle_breed -n 1 --vm oracle
   ```
   Mutation runs are the one job that names a VM (`oracle`). `--testpar "-p mc-server"` runs every mc-server test per mutant with
   fail-fast; `--recheck` re-runs every SURVIVED mutant once (a changed verdict is FLAKY). The report directory
   `U:/mcwt/reports/<name>-<timestamp>/` comes back: `results.txt` (one line per mutant; the last line is the summary) and
   `m<idx>.log`. A mutant whose build did not recompile its crate is STALE-BUILD: no verdict, investigate before triage.
3. Survivors (delegate the first pass to `triage`): classify each as *unreachable in the scenario*, *not observable
   on the server*, *equivalent*, or *a real gap*. Real gaps: strengthen the probe scenario (new events, a second
   variant) until killed. Write the rest into the slice's D-entry in `docs/DECISIONS.md` in one sentence each.
