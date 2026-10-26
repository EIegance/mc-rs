# Feature brief template (fill every section; delete the hints; <= ~250 words)

Read `.claude/agents/builder.md` first and follow it.
In a worktree: `python -I tools/scripts/worktree.py link`, then `git merge --ff-only main` [then `git merge <branch>` if it
builds on an unlanded branch].

# <QUEUE id>: <title>

## What the player gets
<the behaviour in the user's words; the spec section if there is a design doc: `docs/extensions/<x>.md` section N>

## Setting
Key `<key>`, page `<page>`, default `<on|off>` (user's call), applies `<live|next world|restart>`. Server side: <none |
`<file>.properties` key>.

## Where it hooks in
<files / functions; an existing extension to copy the pattern from>

## Test
<the cases: normal use, edge cases that could crash, "off = unchanged" relies on the existing tests>
[Visual: one screenshot of <scene>.] [Perf: GPU ms A/B on <scene>.]

Scope: stay within the brief (list ideas in the report).

## Done
Feature tests pass; commit; `python -I tools/scripts/preland.py --quick` -> `PRELAND OK`; decisions in
`docs/decisions/pending/<slug>.md`; report <= 200 words per builder.md.
