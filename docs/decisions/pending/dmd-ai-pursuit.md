# DMD-AI pursuit (agent dmdai, 2026-11-11)

Built: the plan's AI-1 (keys, state, own RNG stream), the core of AI-2 (approach-point search mode, node budget), AI-3 (new-AI hold, cadence,
ranged cadence), AI-4 (old-AI hold and cadence: enderman, pigman, spider, silverfish) and the new-AI part of AI-5 (memory window and walking to
`last_seen`). User decisions applied: refresh from level 0 (`ai.unlock-level=0`), no creeper breach, no enderman blink (vanilla teleports only).

Decisions taken (spec did not settle them):
- Sight test of the approach point is a body-high ray (feet + 1 to feet + 1), not eye to eye: an enderman's eyes (2.5) are above the roof
  line of a 2-high tunnel, an eye ray from the mouth would always be blocked.
- Candidates for the sight test are spread: a candidate within 2 blocks of an already checked one is skipped, so one roof does not use up all
  `ai.approach-sight-checks` (default 8, config key added beyond the plan's 4).
- A DMD-mode search bypasses the SRV-FARM path memo (it reads sight lines the memo does not track) instead of adding a memo-key bit.
- Waiting mob: re-path only when it or the target changed cell, and on every fourth decision otherwise (`ai.hold-repath-ticks` apart), so a
  world change (a block mined) is noticed within 80 ticks.
- Old AI has no memory / give-up (a held target stays until vanilla drops it); the enderman therefore waits as long as it is angry.
- The hunting spider (DEEP-HUNT) keeps its own cadence; DMD pursuit is off for hunters.

Not built (left in the plan): path costs (fire, water, gates, wither rose, cactus), spider direct chase, investigate, strafing (AI-6), blink and
breach (AI-7, declined), diagonal moves (D4).
