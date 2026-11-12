---
name: land-batch
description: Land several finished option / feature branches in one batch (land.py A B C), with the INTEG branch recipe when they conflict. Use when 2 or more branches are ready.
---

1. Preconditions: `git status -sb` on main shows no `ahead`; `U:/mcwt/reports/land.lock` free; no agent being spawned (it would
   branch from in-flight commits); `remote.py status` disk ok.
2. ONE background call: `python -I tools/scripts/land.py A B C ...` (trial merge, one check, halves on failure). Docs branches ride along.
3. `NOT LANDED n: ... conflicts`: one Haiku INTEG brief (`integ-brief.md`) instead of retrying branch by branch.
4. `LAND FAILED`: `git reset --hard origin/main` at once, then ONE fixer brief with the failing lines.
5. After `LANDED`: `queue_archive.py`, QUEUE rows, doc commits (only now), `remote.py clean-merged`.
Do not spawn builders while a land runs. Batch lands rarely read the preland stamp, so builders do not pay a second preland.
