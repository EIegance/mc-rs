# VOX-HOUSE-SAFETY (slices 1-3 of the VOX gap audit 2026-11-21)

Overhaul only (guards part), no setting; code in `world/vox/menace.rs` (section 4), hooks marked `VOX-HOUSE-SAFETY` in `zombies.rs`, `villagers.rs`, `vox/eval.rs`, `vox/guards.rs`.
Villagers show what they do only through behaviour (walking, the arm swing with the tool); no text, no GUI. Off (`rt.menace.off`, or the overhaul off) = the earlier behaviour.

- **Refuge** (W1): a villager in an infested house, or with the alarm ringing, or already on its way to its refuge, gets (PHASE_EVENT, inside cell) of the nearest *safe* house of its
  village: a registered door whose house is not infested, no monster within 7 blocks of its inside point or 4 of its door (one box query, 56 blocks). Kept 100 ticks and renewed while the
  pick still comes here. The bell only by a quiet day and only when no refuge exists; never while the alarm rings. With nothing at all the villager stays (as before).
- **Flight yields** (needed for the refuge): the vanilla `FleeZombie` (priority 1) outranks the schedule goal, so a villager in an infested house never got to its pick. It now gives way when
  the monster is not nearer the door than the villager (way out free) and a refuge exists; otherwise it flees as in vanilla.
- **Door break** (W3): `break_door_tick` every 20th tick calls `vox_menace_door_break`: a village door alerts the guards at the mob's cell (once per 100 ticks per door). Not marked "threatened" (decision:
  villagers inside would otherwise be sent out through the hammered door).
- **Cornered** (W2): an adult (no guard/bandit) with a monster of an infested house within 1.9 blocks for 8 ticks swings the held item of its trade (stick without one): arm swing, 1 damage, knockback,
  once per 30 ticks. "Cornered" = still in reach after 8 ticks (a villager with a way out is gone by then); no flee-cell search. A child never strikes: with the monster between it and the door it goes to the
  far side of the room (upstairs counts extra, 40-tick keep).
- **Answer first**: with each house / door-break alert the 2 nearest free guards (adult, no target, on duty) get (PHASE_ALERT, that cell) before the alert's own (split) cell and the tactics watch; it ends
  with the infestation. They do not take the gear visit (only already geared guards qualify).
- **Measured** (5 seeds, `voxdefend_report_*`, villagers dead, before -> after): house (1 house) 5 -> 5, house + a second house (`*_with_a_refuge`) 5 -> 0; complex 7 -> 4, complex + refuge 7* -> 0; night 0 -> 0,
  siege 0 -> 0 (identical lines), creeper 0 -> see report. (*the 7 of the 1-house harness; the 2-house harness was not run before.) The one-house case stays: nowhere to go, the villager is cornered.
- Not done: a guard on the door cell (audit slice 6), unreachable archers (slice 5).
