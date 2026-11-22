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
- **Answer first**: with each house / door-break alert, when a villager (no guard) is within 8 blocks of the monster's cell (an empty house is the ordinary alert), the 2 nearest free guards (adult, no
  target, on duty) get (PHASE_ALERT, the doorstep 2 cells outside the nearest door) before the alert's own (split) cell and the tactics watch; at the doorstep their normal alert pick and target goals go
  on. It ends with the infestation. (Going straight to the monster's cell inside made things worse in the harness: complex 1 -> 4 dead, creeper 0 -> 1.) The door-break alert needs a villager behind the door.
- **Measured** (5 seeds, `voxdefend_report_*`, villagers dead, base 64569b136 -> now): house (one house) 5 -> 5 (nowhere to go; no swing happened in it, see below), complex 7 -> 1, creeper 0 -> 0 (cleared in 4 of 5, was 3 of 5;
  booms 3 -> 5 only with the first answer on), night 0 -> 0 and siege 0 -> 0 (identical lines). With a second registered house (`*_with_a_refuge`, `DEFEND_HOUSE2`): house 0, complex 0 dead (no base for the 2-house
  harness: a second door alone also changes the vanilla flight). `voxdefend_report_house_safety_parts`: the same with the first answer / the refuge switched off (`rt.menace.no_answer`, `no_refuge`, tests only).
  The cornered swing is unit-tested (held villager: swings, 1 damage, tool in hand; free one, child, rules off: none) but never fired in the harness: a fleeing villager is not within reach for 8 ticks.
- Town bench (oracle, `town_bench_one_town_of_200`, mean instructions per tick, base -> now): day 3,519,978 -> 3,509,011, dusk 2,941,518 -> 2,930,863, night 3,050,235 -> 3,038,806, siege 5,391,367 -> 5,378,566
  (-0.2 .. -0.4 %: noise; the new code runs only with an infested house or a hammered door).
- Screenshot: `tools/screens/scenes/voxhouse_cornered.txt` (Rust-only still of the poses: tool in hand, swing, child behind), `U:/mcwt/reports/vox-house-safety-shots/cornered_swing.png`.
- Not done: a guard on the door cell (audit slice 6), unreachable archers (slice 5).
