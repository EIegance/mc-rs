---
name: slice
description: Run one port slice of the Minecraft 1.6.4 Rust rewrite end to end with the agent pipeline - spec, probe capture, Sonnet porter, focused oracle test, snapshot verify, mutants, docs, commit. Use when starting the next feature slice (D-number) or when asked to "do a slice".
---

# One slice, pipelined

Roles: **you (Opus) coordinate and think**; `porter` (Sonnet) writes probe + port + test until identical;
`triage` (Haiku) does mechanical work (mutant lists, log triage, doc rows). Fable only for a divergence that
survived two Opus attempts, or redstone/renderer-ordering puzzles. Never sleep-wait on a test: launch it in the
background and do the next useful thing.

## 1. Spec (you, ~10 min, no code)
Read the vanilla classes in `reference/src/client/net/minecraft/...` for the slice. Write a brief for the porter:
- the D-number, goal, and the **exact vanilla methods** (file + method names) to port, in call order;
- the observable effects to expect (packets, sounds, statuses, Random draws, synced data);
- the probe scenario: variant name, ticks, what happens at which tick (copy an existing variant as template:
  `PlayerProbe.java` "attack" / "breed" place mobs level with the player; suites live in `tools/scripts/oracle.py`);
- what may panic as "not ported" (explicit list), and files it should touch.
Keep the brief self-contained: the porter has none of this conversation.

## 2. Port (porter, background)
`Agent(subagent_type="porter", run_in_background=true, prompt=<brief>)`. It captures the golden itself
(`python -I tools/scripts/oracle.py -j 8 <suite>`), ports, and iterates on
`python -I tools/scripts/testpar.py --profile release -k <test>` until identical. While it runs: spec the next slice,
review the previous slice's mutation report, or update docs. Do not edit the files it owns.

## 3. Review (you)
Read the porter's diff (`git diff`), check it against the vanilla methods (ordering, float/int casts, which Random,
event order). Ask the porter (SendMessage) for fixes rather than rewriting yourself unless it is a one-liner.

## 4. Commit + verify (background)
Docs: one D-entry in `docs/DECISIONS.md`, a row in `docs/FIDELITY.md` (triage can draft). Commit (conventional
message, what was verified). Then launch `/verify` on that commit in the background and start the next slice. Push
only after `VERIFY OK`; on failure fix forward before anything else.

## 5. Mutants (background)
`triage` writes `tests/mutants/D<n>_<name>.py` from the slice's diff (20-30 one-line mutants on constants, branches,
ordering, Random draws). Run `/mutate`. Survivors: strengthen the scenario or explain them in the D-entry.

## Bookkeeping
Note each agent's token use and wall time in `docs/PROGRESS.md` (session table) so the workflow can be tuned.
