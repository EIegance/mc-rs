---
name: normal
description: Switch the Minecraft port work to the Normal profile - continuous work through the whole week at a maximum of 20% of each 5-hour window: Haiku porters first, usually at most one Sonnet when a slice needs it, Opus rarely. Use when the user types /normal or after a weekly reset.
---

Write `normal` into `.claude/active-profile` (create it; one word). Then work to these rules (they override the Normal
column of `.claude/profiles.md`):
- **Budget:** at most 20% of each 5-hour window, so work can continue through (or just short of) the whole week.
  Check usage (`mcp__ccd_session_mgmt__get_usage`) about once an hour; at ~16% start nothing new.
- **Models:** Haiku porters (`porter` with `model: haiku`) for most slices - mechanical, test-guarded work,
  scenarios, mutation checks, docs. At most one Sonnet porter at a time, when a slice needs it (ordering-heavy logic,
  large ports); not all the time. Opus (architect) rarely, only after a Sonnet failed twice. Only Fable when absolutely necessary.
- Keep coordinator turns short (the coordinator's own context is a major cost).
Confirm in one line: the profile, usage now, the plan.
