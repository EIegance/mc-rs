---
name: mutate
description: Mutation-test a committed slice of the Minecraft Rust port in parallel worktrees and triage survivors. Use after a slice is committed, or to re-check old survivors.
---

# Mutation testing a slice

1. Mutants file `tests/mutants/D<n>_<name>.py`: `MUTS = [(path, old, new), ...]`, each `old` a unique exact snippet
   of the committed source (one line or a few), `new` one plausible slip: a constant +-1, `<` vs `<=`, a dropped
   statement, a wrong Random, swapped order, a missing event. 20-30 per slice; delegate writing it to `triage` with
   the slice's `git show --stat` + diff hunks.
2. Run in the background (it resets `U:/mcwt/w0..` to HEAD, so commit first):
   ```bash
   python -I tools/scripts/mutate.py tests/mutants/D110_breed.py --test mc-server/oracle_breed -n 6
   ```
   Report: `U:/mcwt/reports/mutate-<name>.txt` (last line is the summary).
3. Survivors (delegate the first pass to `triage`): classify each as *unreachable in the scenario*, *not observable
   on the server*, *equivalent*, or *a real gap*. Real gaps: strengthen the probe scenario (new events, a second
   variant) until killed. Write the rest into the slice's D-entry in `docs/DECISIONS.md` in one sentence each.
