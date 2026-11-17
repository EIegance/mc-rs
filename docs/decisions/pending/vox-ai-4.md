# vox-ai-4 (intent): decisions
- Carrier: a new metadata byte, index 20 (`META_INTENT`), not the high bits of the activity byte (the client compares the activity with `!= 0` / `==` in many places). Bit 7 is the arrival nod. COMPAT 39; no version kick, an old client ignores the index.
- Gate: everything runs only with `vox_village_life` on (the "Village Life" setting) and a VOX villager; off = intent 0 and the 0.6 literals.
- Rain: `phase_intent` turns TO_MEET / TO_FIELD into SHELTER; work, bed and carry keep their cue and `walk_speed` raises them to 0.7 in rain. `is_raining()` (world-wide), not per cell.
- Late = 300 ticks past the work / sleep start on the villager's own clock (offset and profession frame included); one constant `LATE_TICKS`.
- Speeds: 0.6 normal (all non-hurried, incl. NONE), 0.7 rain / shelter / late, 0.85 alarm. Callers changed: schedule, deliver, events, farm, plaza, larder, pens; patrols and cleric keep their literals (guards on watch are not hurried; an alarm sends guards through PHASE_EVENT).
- The head (path, then goal on the last 6 blocks), the tool on the way to work and the carried stack are server side (LookControl + equipment slot 0, already synced), so old clients see them too; the client draws the poses (alarm arms up, bed head + yawn, nod) from the byte. Hurried gait is the natural limb swing of the faster walk.
- Not done (briefed out): give-up head shake / smoke (user: no), stuck-walker look left/right (needs AI-1 stages), door closing.
