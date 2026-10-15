---
name: handoff
description: Close this coordinator session cleanly so a fresh one continues cheaply - land finished work, update the docs/PROGRESS.md index and docs/QUEUE.md, start a fresh session. Use at ~250k tokens of coordinator context with nothing running, before a PC restart, or when the user types /handoff.
---

1. Wait until no agent and no background command is running (or ask agents to commit a WIP in their worktree).
2. Land finished branches: `python -I tools/scripts/land.py <branch> ...`.
3. `docs/PROGRESS.md`: keep it an index under 50 lines (current goal, state, area table). Session detail goes to the
   top of `docs/history/PROGRESS_LOG.md`, a few lines at most.
4. `docs/QUEUE.md`: statuses current, new items from this session ranked in.
5. Commit and push (`land.py` with no branch verifies and pushes main).
6. Start the fresh session yourself (`mcp__ccd_session__start_session`, context "fresh") with the prompt
   "Read CLAUDE.md and docs/PROGRESS.md, then work the top of docs/QUEUE.md." and tell the user in one line.
