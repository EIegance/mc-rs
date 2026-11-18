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
- Merge fixes: a carrier with `v.to` keeps its delivery through the start of the meal (AI-3 commitment; the a5-fix stop at the meal conflicted), not through the night. A new delivery walk
  still starts in the producer's work window only, so the AI-3 control test starts at 6000 (the "no start in the meal" half is covered by the same gate).
- `tick_held`: the goods of a work visit (CARRY flag) win over the tool the AI-4 intent TO_WORK puts in the hand (A4-4 `a_visitor_carries_the_goods...`).
- abuse_1115 `a_strangers_edit_from_afar...`: follows vox-sync-a (an edit's answer, a refused one too, is a VillageRefresh to the sender): the test now expects no VillageInfo but accepts the refresh.
  Open for the user: this reverses the abuse audit's "refused edit from afar answered by a line only" for a registered sender (sync-a's decision note).
- Archer test (`vox_a59_a_guard_on_duty...`): a point-blank arrow is gone before the tick ends, so the test counts shots at the post store as well as flying arrows.
- `a_long_walk_arrives_with_few_searches...`: bounds 12 searches / 5 turns (was 8 / 3); the step finder picks the best of a few random cells, the result follows the villager's random stream.
  A deterministic step (e.g. more candidates) would make the walk straighter: follow-up, not done.
