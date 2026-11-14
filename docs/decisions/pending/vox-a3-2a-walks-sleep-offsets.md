# VOX A3-2a: walks, sleep, offsets (builder, 2026-11-14)

- F2 confirmed by a world test (`walk_tests::a_target_beyond_the_follow_range...`): `nav_move_to` to a target 35 blocks away returns no path (follow range 16); `vox_walk_to` makes a step.
- `vox_walk_to`: direct within follow range - 2, else the best of the 10 `target_finder_ext(14, 3, towards)` candidates (favour = closest to the target, standable cells first). A failed search backs off 20 ticks. Progress = squared distance to the final target shrinks by 0.5; none for `walk.giveup` ticks = given up. State in `rt.walks` (never saved, pruned by age).
- Give-up for the day = flag bits `UNREACH_BED/JOB/BELL` on the villager (cleared at the dawn evaluation); `vox_pick` returns none for that phase. New hint code 17 "Couldn't reach its bed" (mc-net, rules, client text; old clients show "Not met", no COMPAT bump). Job and bell reuse the existing hints.
- Sleep: snap at 1.5 blocks (2.5 when the path ended), position midway on the bed, yaw of the bed direction. A hit sets `WOKEN` (up till dawn) and steps out. An alarm wakes only the ringer (its phase changes); other villagers stay in bed as the alarm design already says. `SLEEPING_NOW` is dropped when a villager is loaded from NBT.
- Offsets: only with `vox_village_life`; they shift only the daily `rules::activity` (events, chests, shows use the real clock). `vox_pick` re-picks every 10 goal ticks, every tick while any alarm rings.
- L9: the bell chest's room is checked before the allocating deposit split; the chest pick of a villager with no running goal runs once per 20 ticks.
- Not replaced: the loiter nav in the gather phase (random cell within 4 blocks); patrols.rs is A3-2b's.
- Small edits outside the listed files: `vox_ext/{mod,types}.rs` (VoxWalk, 4 flag bits), `eval.rs` (hint + clear mask), `nbt.rs`, `world/vox/mod.rs`, mc-net hint const, client hint text.
- ibm had 98 GB free, under the 313 GB the job estimate wants for a new target; ran with `--force-disk`.
