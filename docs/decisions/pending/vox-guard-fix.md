# vox-guard-fix (playtest 0.7.16 items 5-10)
- One post per patrol: only the gear-up VISIT is shared (the patrol gathers at the best-ranked member's post). Each guard still claims its own post block (the claim
  system and the stores are untouched); sharing the claim itself would need a bigger change to the POI claims. Runtime only: no save-format change.
- A guard that stays out of the patrol at night (garrison, low morale, no exit) now walks rounds instead of standing at its post.
- Alert = new runtime state, not the alarm: the alarm also moves every villager, and nobody rings it by themselves (THREATS). The alert only moves guards.
  Triggers: a monster hurting a villager, a siege start, a monster inside the village radius (when a player is near the bell). Lasts 600 ticks.
- Speed 0.68 chosen from `speed = 0.5 * factor`, `blocks/s = 44 * speed^2` (the move control squares it): 5.0 b/s.
- Range 20 / 10 (was 16 / 8): +25 %.
- Arm pose uses a new bit (17) of villager metadata 17; old clients ignore it: no COMPAT bump (no new packet, block or item, no world format change).
- The alarm's guard run (7.8 b/s intent) and bandits' chase speed (1.2) are untouched: not "toward mobs" for guards.
