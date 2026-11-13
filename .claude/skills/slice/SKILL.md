---
name: slice
description: Run one work item of the Minecraft 1.6.4 Rust game end to end with the agent pipeline - pick from docs/QUEUE.md, brief a builder (features) or porter (parity fixes), review its short report, land with land.py. Use when starting the next work item or when asked to "do a slice".
---

Rules live in `docs/ref/WORKFLOW.md` (lanes, allocation, briefs, Done checklist, landing, builds).

1. Pick the top `todo` item of `docs/QUEUE.md` (grep `git log` for its id first: rows go stale); mark it
   `running <agent>`.
2. Feature (the default): brief from `.claude/skills/slice/feature-brief.md` (<= ~250 words), agent `builder`.
   Parity bug (game differs from 1.6.4 with extensions off): `docs/ref/PARITY.md`, brief from `brief.md`, agent `porter`.
3. Before spawning: `git status -sb` on main shows no `ahead` and `U:/mcwt/reports/land.lock` is free (agents reset to origin/main).
   Launch the agent with `isolation: "worktree"`, in the background. Skills for bigger shapes: `alpha`, `audit`, `land-batch`, `ask`.
4. On its report: send it back if a Done-checklist item is missing. Otherwise land: `python -I tools/scripts/land.py
   <branch>` (fast) for features, `land.py --full <branch>` for parity fixes -> `LANDED` / `LAND FAILED at <step>`.
5. Update the QUEUE row (`landed <sha>`).
