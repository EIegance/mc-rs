# Feature brief template (fill every section; delete the hints; <= ~250 words)

[Only when not started as the `builder` agent type: read `.claude/agents/builder.md` first and follow it.]
In a worktree: `python -I tools/scripts/worktree.py link`, then `git reset --hard origin/main` [then `git merge <branch>` if it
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
Feature tests pass; commit the code AND the decision note (`docs/decisions/pending/<slug>.md`), then the one
`python -I tools/scripts/preland.py --quick --vm auto` -> `PRELAND OK`; no commit after it (it voids the stamp); report <= 200
words per builder.md. [`lands alone`: add only when this branch lands alone; a fix after the preland then reruns the whole preland.]
[ALPHA brief: see `.claude/skills/alpha/alpha-brief.md` instead of this Done.]
