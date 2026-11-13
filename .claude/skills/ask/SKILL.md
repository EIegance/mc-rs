---
name: ask
description: Put feature decisions to the user as questionnaire rounds (AskUserQuestion), record each answer in the design doc. Use before planning a feature that has choices only the user can make.
---

Memory `ask-via-questionnaire` (user 2026-11-10): clickable questions, never a text list.
- Rounds of <= 4 `AskUserQuestion` questions; recommendation first, marked "(Recommended)". Ask only what the user will see or feel
  (look, numbers, defaults, on/off), never implementation choices.
- After each round append the answers at once to `docs/extensions/<feature>/ANSWERS.md` (question, answer, date); the plan reads that file.
- User away (`unattended-nights`): ask nothing, pick the recommended option, list the picks for the morning report.
