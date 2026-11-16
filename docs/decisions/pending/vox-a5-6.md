# VOX A5-6: trade XP levels, day frame, duties, moon week, elders (2026-11-16)

Branch `vox-a5-6`. Spec: ALPHA5.md 1.7 + user answers, `village-life-review.md` 1/3/7. Switches: trade XP under `vox_levels` + `vox_village_work` + `levels.trade-xp`;
everything else under `vox_village_work` (+ `vox_village_life` for the shows). Off = alpha 4.

## Decisions (the spec did not settle these)
- **XP gains are held at the next level's threshold** (the bar is full and locked, no carry-over). The level rises at the close of the trade screen (40 ticks, the vanilla
  `level_up_countdown` field, free under VOX; its end plays the vanilla level-up sparkle) or at the next dawn (building after trading), only when the next level's
  needs were met at the last dawn (`need_bits`, no scan).
- **Decay**: from the second bad day the XP earned above the level's threshold halves; the third takes a level and the XP falls to the lower threshold. `Villager.progress`
  is kept as a display mirror (share of the bar x days of the next level) so the Ledger's old number still moves; a switch-off continues from it.
- **Guards earn `levels.xp-per-kill` per kill** (credited where the kill count is read); the witch's bigger XP is not split out (the count has no kind). Their loot trades
  give XP like any trade. Consul, nitwit, unemployed keep good-day progress.
- **One frame, bent three ways** (`vox_ext/frame.rs`): the villager's clock goes through `frame_time` before `rules::activity` and the beats: profession hours
  (fisherman starts at `hours.early-start` 500 and so is home early; librarian / cartographer / nitwit start at `hours.late-start` 3000; two new keys), an elder's
  work ends at `elder.work-end`, a rest day's at `moon.rest-work-end` (work still happens in the morning, as the config of A5-0 reads), the full moon's gathering, meal and
  sleep come `moon.full-early-home` earlier. Children: all-day play on a rest day, bed early on a full moon. Guards sleep until `moon.full-sleep-until` the morning after.
- **Duty of the day** (`work::duty_of_day`, hash of uuid + day, never saved): visible effects done here are fitting / tool round / wall walk / Consul rounds (a visit to
  another worker's station in the last slot of the work window, once worked, audience only), the librarian's reading day (sits at the gathering), the child's shadow day.
  `Delivery` and `FeedRun` are the hooks of A5-3 / A5-5: they read `work::duty_of_day(prof, false, beats::uuid_hash(vox_key(e)), day)`; nothing here moves items.
- **Child follows a worker**: on a shadow day (about every second day) in the work window outside the play windows the child stands at a worker's station near it and
  watches (K_WATCH beat). "Learns the trade" has no effect on the child's later profession yet (needs a saved field; left out).
- **Elder**: no ageing exists in this game, so "no ageing" is the status quo; a Master's work ends at `elder.work-end` and it sits at the gathering instead of loitering.
- **Babies**: `growth.baby-ticks` (48000) is the age a newborn starts at (both the VOX and the vanilla breeding site); existing children keep their age.

## Left out / for the coordinator
- Moon flavour beyond the rest day and the early night (a "day type" line in the Ledger) needs a channel kind: not done (COMPAT unchanged: no packet or block change).
- The plaza / seats for children around the elder are A5-4's; the elder only sits at the bell for now.
