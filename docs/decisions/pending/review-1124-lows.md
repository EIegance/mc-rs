# review-1124-lows (items 5-10 of the warden / ATM-6 / cleric review)

All six fixed; none skipped (each is a bug of the new extensions, no vanilla path touched; each has a test).
- 5 warden pick: the scan takes only guards of the ringing village (`vox_rec_of_villager == record`) that are not out on a night patrol; `vox_warden_free`
  (also used by the rally) refuses a guard in `rt.assign` (patrol squad book).
- 6 give-up: `WardenRt.gave_up (village, guard, door)`, set when the walk back is given up, skipped in the pick, cleared when the village's alarm ends.
  (The give-up recording itself sits in the leash hook, which needs the walker: covered by the pick/clear test only.)
- 7 rally: the stand's one try is marked `done` also when a creeper, no villager near, or no candidate (a villager who comes later no longer
  starts a rally for that stand: one try per stand, as the doc says).
- 8 cast arms: `eval.rs` ends the cast when the summon gate is false and CASTING_NOW is set (switch off live, profession change).
- 9 ATM-7: `Post.shafts` freed after `TAAU_IDLE_FRAMES` frames without shafts (also with no world scope at all); a failed `Shafts::new` latches and is
  retried at most once per that many frames.
- 10 warden: `!parts.guards` clears posts, quiet and gave_up.
