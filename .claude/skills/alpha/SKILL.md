---
name: alpha
description: Code-first alpha of a big feature (user 2026-10-28, first use: villagers) - questionnaire, one plan, parallel builders with light tests, one integration, a user test checklist. Use when the user wants a feature built fast and tested by playing.
---

Memory `code-first-alpha`: the user would rather play an alpha and then fix bugs than get a polished first version.
1. `ask` (see that skill): rounds of decisions; answers appended to `docs/extensions/<f>/ANSWERS.md` at once.
2. ONE Opus plan (agent `architect`, job 4): the user's decisions, the numbers, work packages with DISJOINT files, the shared contract
   (types, packet ids, setting keys). Alpha plans may exceed the 150-line cap; put the numbers in a second file.
3. Builders from `alpha-brief.md`, one per package, all spawned in ONE message.
4. One INTEG branch (`land-batch/integ-brief.md`) and ONE preland on it; packages do not preland.
5. A Haiku writes `docs/extensions/<f>/TEST-PLAN.md` from the package reports: in-game steps + expected result, grouped by setting.
6. After the playtest: the user's notes become fix rows; a test per fixed bug (this is where the full tests come back).
