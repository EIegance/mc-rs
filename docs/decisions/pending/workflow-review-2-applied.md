## D-pending: workflow review 2 quick wins applied (2026-11-10)

Applied (user approved all of `workflow-review-2.md`): QUEUE trimmed + `queue_archive.py`, `remote.py --summary` (+ builder/porter
use it), builder reading rule + report-to-file, pace skill rewritten to the 99.9 % weekly rule, `pace.py`, WORKFLOW fixes,
`archive_pending.py` called by land.py.

Choices where the spec left room:
- QUEUE.md ends at ~21.6 KB, not under 20: rows still open or `partly` / `todo` / `after ...` stay. Closed = a status starting
  landed / done / closed / dropped / superseded / merged / shelved / no-go / accepted / not reproduced / re-checked (last cell, or the
  text right after the id in the old `| Q1 | landed ... |` tables). A dated section older than 14 days with no open row (todo, running,
  next, plan, spec, partly, low, later, waiting, queued) goes over whole (also bullet-only notes: 2026-10-19..21 night notes).
  `--stale-days 0` turns that off. The archive keeps the rows verbatim.
- `--summary` is opt-in (flag or `MCR_SUMMARY=1`), not auto-detected from the worktree; builder.md / porter.md pass it. preland.py
  needs no change: it already writes remote logs to files (the flake gate parses them) and prints tails.
- Pending archive: files <= 8 KB whose last commit is older than 7 days; bigger files stay (design docs). Not done: the review's
  `Read(./docs/decisions/archive/**)` deny rule in `.claude/settings.json` (a permission change: the coordinator decides) and moving
  big pending files to `docs/extensions/`.
- `pace.py` takes the weekly % as an argument (no usage API in the repo); rate defaults to 99.9/168 for a week from 0 %.
- Not touched (coordinator): memory files, architect.md primer by lane, review item 8 model split beyond the advisor cap.
