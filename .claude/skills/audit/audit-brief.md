# Audit brief template

Agent `architect`. Read-only except your one report; no cargo, no VM jobs. Worktree: `worktree.py link`, `git reset --hard origin/main`.
Class: <ONE bug class>. Scope: <dirs>. Symptom / threat model: <what the user saw>. Do not touch / do not remove: <list>.
Method: grep every site of <pattern> into a table (file:line, what it does, verdict), verify each by reading it.
Report `docs/decisions/pending/<class>-audit.md` (<= 120 lines): findings ranked (Where / Impact / Repro / Fix / size), then
"Fix packages" (disjoint files, each a ready builder brief with its table test). Commit it (`docs:`); final message <= 12 lines.
