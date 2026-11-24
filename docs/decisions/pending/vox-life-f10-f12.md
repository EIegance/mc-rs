# VOX-LIFE F10 / F12 (branch vox-life-f10)

Audit: `U:/mcwt/reports/vox-life-audit-1123.md`. Behaviour only, no text, no setting (both live in the village-life VOX paths, off with it).

## F10: path-search back-off (`world/vox/walk.rs`)
- A failed search now backs off 20, 40, 80, 160 ticks (was a flat 20). The 4th failure in a row gives the target up (`gave_up`; the callers then set the
  per-kind `unreach` as before, so the plaza / meal pick another seat).
- A given-up target cell is remembered village-wide for 400 ticks: a fresh walk to it by another villager is given up without a search (a blob learns once).
- A walker at the end of its path within 2 blocks of the target but not on it (cell taken / way ends short) does not search again within 20 ticks of its last
  search; after 200 ticks of that it gives the target up and the cell is remembered like above.
- Decision: 4 failures / 400 ticks / 200 ticks / 2 blocks are my picks (spec silent). A successful partial path counts as a success.

## F12: friendships (`vox_ext/beats.rs` `match_friends`, `world/vox/beats.rs` `beat_friend_of`)
- Friendship is a matching per bell and day: pair hash (mixed with the day) rolled against `beats.friend-chance`, then greedy over the lowest hashes, a villager once.
  Mutual, at most ONE friend each (the brief said 1-2; 1 keeps the pair spot and the walk-home pair unchanged).
- A villager that was not loaded when the matching was built is matched later among the other newcomers only, so a seen pair never changes during the day.
- Side effect: a villager no pair roll passes has no friend today (before: the one best pair was rolled once).
