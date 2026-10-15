---
name: slice
description: Run one port slice of the Minecraft 1.6.4 Rust rewrite end to end with the agent pipeline - pick from docs/QUEUE.md, brief an agent, review its one-line result, land with land.py. Use when starting the next work item or when asked to "do a slice".
---

Rules live in `docs/ref/WORKFLOW.md` (allocation table, briefs, Done checklist, landing, handoff); read it once per
coordinator session.

1. Pick the top `todo` item of `docs/QUEUE.md`; mark it `running <agent>`.
2. Brief from `.claude/skills/slice/brief.md` (<= ~350 words, exact files and vanilla methods, ends with the Done
   checklist). Ordering-heavy slices: an `architect` spec first.
3. Launch the agent from the allocation table with `isolation: "worktree"`, in the background.
4. On its report: reject it if a Done-checklist item is missing (SendMessage back). Otherwise land it, in batches of
   2-3: `python -I tools/scripts/land.py <branch> ...` -> `LANDED` / `LAND FAILED at <step>`.
5. Mutants for the landed slice: `mutgen.py` + `remote.py mutate` on the VM (a Haiku can drive it); survivors become
   QUEUE items.
6. Update the QUEUE row (`landed <sha>`).
