---
name: normal
description: Switch the Minecraft port work to the Normal profile - steady progress at 40-60% of each 5-hour window: Opus coordinator, one or two Sonnet porters, architect for ordering-heavy specs. Use when the user types /normal or after a weekly reset.
---

Write `normal` into `.claude/active-profile` (create it; one word). Then apply the Normal column of
`.claude/profiles.md` from now on (Opus coordinator at high effort - set it with `mcp__ccd_session_mgmt__set_session_effort`
if the session runs lower). Check usage once (`mcp__ccd_session_mgmt__get_usage`) to place this session against the
40-60% target, and confirm in one line which profile is active and the plan (porters to start).
