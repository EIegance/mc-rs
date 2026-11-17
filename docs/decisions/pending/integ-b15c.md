# integ-b15c: merge of vox-ai-3 / 4 / 6 and audit P2 (2026-11-16)

Decisions beyond the audit recipe (`U:/mcwt/reports/vox-ai-audit-1116.md`):
- M3: `rt.next_goto` is a `HashMap<u64, (tick, goto)>` by entity id; `vox_goal_stop` takes the id and removes the entry.
- M1: the existing `vox_a59_a_fletcher_walks_the_bow_and_then_the_arrows_to_the_post` covers "a fletcher still delivers a bow" (it fails without `Prof::Fletcher`).
- M4: `eta_skip` uses `PACE * vox_pace / 0.6`.
- M5: `World::vox_alarm_at(x, z)` (village-local) is shared by `vox_hurry` and the intent; `vox_intent_now` takes the entity.
- M6: `phase_intent(PHASE_BEAT)` is NONE; `vox_intent_now` raises it to TO_WORK only when the cached beat kind is K_WORK.
- M10: the K_DOOR scene stands two cells inside the door (one further in); no skip rule in the last work slot.
- P2-6: retry wait per kind and day: 2400, 4800, then 24000 (dawn clears it); counts in `rt.unreach_n`.
- P2-9: `rt.unreach` / `unreach_n` entries are dropped when every wait ended over a day ago (pruned at a give-up; not saved).
- P2-7: a given-up delivery walk calls `vox_deliver_abort`; the show walk sets the new `unreach::EVENT` (N = 7) and the override pick skips PHASE_EVENT while it lasts.
- P2-8: `guard_bed` (billet, bed, blocked) falls back to the other bed or none; the day round waypoint of the next slot is used while JOB or OTHER is given up.
- Not done (P1 gates package, other builder): findings 1-4, 10.
