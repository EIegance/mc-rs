---
name: slice
description: Run one port slice of the Minecraft 1.6.4 Rust rewrite end to end with the agent pipeline - spec, porter (Sonnet) in the main tree or a worktree, review, commit, background verify and mutants, docs. Use when starting the next feature slice (D-number) or when asked to "do a slice".
---

# One slice, pipelined

Follow the active profile (`.claude/active-profile`, rules in `.claude/profiles.md`): it sets how many porters run at
once, efforts, when `architect` / `fable` are used, mutant counts and the verify cadence. Never sleep-wait on a test:
launch it in the background (`run_in_background`) and do the next useful thing; wait with `Monitor`, not `sleep`.

## 1. Spec (you, or `architect` for ordering-heavy slices)
Read the vanilla classes (`reference/src/client/net/minecraft/...`) in ranges. Fill `.claude/skills/slice/brief.md`
(the template) - the porter has none of this conversation, so the brief must be complete: methods in call order with
files, observable effects, pitfalls, the scenario (as `Scenario<Name>.java` + `oracle/suites/world<name>.json`), what
may panic as not ported, files it owns, and the profile's scope line.

## 2. Port (`porter`, background)
- One slice: `Agent(subagent_type="porter", run_in_background=true, prompt=<brief>)` in the main tree.
- Parallel slices: **commit and push first** (an agent worktree starts at the pushed `main`), then each extra porter
  with `isolation: "worktree"` and the brief's worktree line. Give parallel porters disjoint files where you can; new
  scenarios and suites are separate files, so the probe no longer collides.
- Meanwhile: spec the next slice, review the previous one, docs. Do not edit files a running porter owns.

## 3. Review (you; `architect` for a large or subtle diff)
`git diff` (or the branch) against the vanilla methods: ordering, casts, which Random, event order, unreached paths
panicking. Send fixes back to the same agent (`SendMessage`) unless they are one-liners.

## 4. Merge, commit, verify
- Worktree branch: `git merge --no-edit <branch>`; then remove the worktree safely: first remove its junctions
  (`cmd //c rmdir <worktree>/<link>` for every entry of `LINKS` in `tools/scripts/worktree.py`), then
  `git worktree remove --force <path>` and `git branch -d <branch>`. Never delete a worktree with its junctions in
  place (the deletion would follow them into the main tree's goldens and toolchains).
- If probe or suites changed for two slices at once: re-capture both suites (`/capture`) and check the goldens are
  byte-identical (the manifest hashes).
- Docs: the D-entry in `docs/DECISIONS.md`, a row in `docs/FIDELITY.md`. Commit (conventional, what was verified).
- `/verify` in the background; push on `VERIFY OK` (per the profile's cadence); on failure fix forward first.

## 5. Mutants (background)
`python -I tools/scripts/mutgen.py <rev> -o tests/mutants/D<n>_<name>.py --max <profile>`; a `triage` review if the
profile has it; then `/mutate` (use `--base` to run two mutation jobs at once). Survivors: explain in the D-entry, or
(Aggressive) hand them to a porter as a scenario to strengthen.

## 6. Pace
At the profile's cadence check usage once (`mcp__ccd_session_mgmt__get_usage`) and follow the pacing rules in
`.claude/profiles.md`; at the profile's context threshold use `/handoff`.


## Token rules (2026-10-15)
Briefs point the agent at `.claude/agents/porter.md` and name the exact files / methods (<= ~350 words); never tell it to read CLAUDE.md, HANDOFF, the ledger, PERF or DECISIONS.md. On merge: `cat docs/decisions/pending/<slug>.md >> docs/DECISIONS.md` with the number substituted (sed on the D-pending heading), `git rm` the pending file. Merge 2-3 slices, then one verify + screens run, then push.
