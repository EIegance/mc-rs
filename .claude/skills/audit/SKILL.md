---
name: audit
description: Bug-class audit (user priority: audits > their bugs > optimisation > features) - one class, grep every site, ranked findings, fix packages ready as builder briefs. Read-only, no VM load.
---

Agent `architect` (job 5) or `reviewer`, brief from `audit-brief.md`. Read-only: it runs beside VM-bound builders and needs no VM slot.
- ONE bug class, the scope dirs, the symptom or threat model, a do-not-touch list (memory `deep-look-keep`: DEEP-AUDIT removed the
  Deep's void dust, reverted in 391d7bf5f).
- Method: grep every site into a table, verify each by file:line; no guesses.
- Report `docs/decisions/pending/<class>-audit.md`, <= 120 lines: findings ranked with Where / Impact / Repro / Fix / size, then "Fix
  packages": groups with disjoint files, each ready to paste as a builder brief with its table test.
- The coordinator reads only the fix-package list and starts one fixer builder per package (`slice` / `land-batch`).
