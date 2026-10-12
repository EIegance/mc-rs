---
name: handoff
description: Close this coordinator session cleanly so a fresh one can continue cheaply - finish or park running work, update docs/PROGRESS.md and HANDOFF, commit, and tell the user what to paste into the new session. Use at the profile's context threshold (see .claude/profiles.md), before a PC restart, or when the user types /handoff.
---

The coordinator's own context is the biggest per-turn cost; a fresh session that reads the docs is far cheaper than a
long one. Steps:

1. Running work: let agents finish their current step or ask them (SendMessage) to commit a WIP in their worktree;
   stop background jobs that cannot finish soon (`TaskStop`) and note where their logs are.
2. Merge finished worktree branches (see `/slice` step 4), run `/verify` on the result if anything is unverified,
   push what is verified.
3. `docs/PROGRESS.md`: a short entry - what changed, what is verified (test lines), what is open (unmerged branches,
   unverified commits, mutation survivors to explain), the next 3 steps with a one-line brief each. Keep
   `docs/HANDOFF.md`'s "last updated" line current.
4. Commit (`docs: handoff ...`) and push.
5. Tell the user in 3-4 lines: the state, and the line to start the next session with, e.g.
   `Read CLAUDE.md, docs/HANDOFF.md and the top of docs/PROGRESS.md, then continue with next step 1 under /aggressive.`
