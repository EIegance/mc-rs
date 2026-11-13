# ALPHA brief template (<= ~250 words)

[Only when not started as the `builder` agent type: read `.claude/agents/builder.md`.] ALPHA overrides builder.md's Tests bullet and
preland rule. Worktree: `python -I tools/scripts/worktree.py link`, then `git reset --hard origin/main`.

# <id>: <package> of <feature>
Plan: `docs/extensions/<f>/PLAN.md` section <n> (read only that); answers: `ANSWERS.md`. Files you own: <list; disjoint from the other
packages>. Contract you must follow: <types / ids / keys>. Setting: `<key>`, page, default.

## Done
Compiles (`remote.py clippy --summary --one-pass -p <crate>`), <= 3 smoke tests via `-k`, off = vanilla early return, commit code and
decision note, report <= 150 words (what works, what is stubbed, the in-game steps to check it). No preland, no edge-case matrix, no
screenshot, no bench.
