# integ-b23: vox playtest fixes + station screen + held tools + studio-ux (for 0.7.17)

Merged into origin/main 0619ede12: vox-guard-fix (ccc3e776d), vox-life-fix (2131d4fdc), vox-scaffold (34cf13cc3), studio-ux (9aa4402ae),
vox-ui-114 (a6c75caa6), vox-look-fix (b5a7081fc). Review: `U:/mcwt/reports/vox-playtest-review.md`.

## Merge fallout
- `town_bench.rs` EXPECTED_STATE: textual conflict (guard-fix vs main's vox-perf-2). Resolved with guard-fix's comment, then the value
  was re-recorded on the merged tree (guard-fix, life-fix, scaffold and the review fixes below each change what a village decides: night
  rounds, alert, farmer and meal windows). The new value is the merged one on purpose.
- `vox/mod.rs`: both test modules (`bed_pose_tests`, `scaffold_tests`) kept. `mc-update/src/lib.rs` COMPAT: see below.

## Review fixes applied (each with a test)
- guard-fix HIGH: a monster merely inside the village radius is no guard alert (events.rs). Alerts remain: monster hurts a villager,
  siege start, rung alarm. Test `voxguard_a_monster_inside_the_radius_is_no_alert`.
- guard-fix LOW: giving up a PHASE_ALERT walk sets no UNREACH_BELL dawn flag.
- life-fix MED: farmers: the 80-tick no-progress rule only applies when no path runs, and then drops the cell from the pass only, not
  from today's list (`voxlife_a_detour_round_a_fence_does_not_empty_the_field`).
- life-fix MED: a villager that gave up its gathering spot eats at home (bed) in the meal phase (plaza.rs test updated).
- scaffold MED: save slot 16 is tagged `0x5CAF_0000 | n` (n = 0 saves 0); an old save's other value there reads as no scaffold. No
  SAVE_VERSION bump. Test `slot_16_of_an_old_save_is_no_scaffold_count`.
- scaffold LOW: a repair from the pillar top ends after 1200 ticks of the job (the mason comes down and can sleep).
- ui-114 LOW-MED: the Station message is answered at most every 5 ticks per player (`vox_station_at`); the click is still the use.
- look-fix MED: wall-bell conversion: the post top is cosmetic (placed only into air), the post's own fence id is used, tall grass /
  snow layer above the bell is replaced by the arm, and as the last resort a legacy wall bell whose side fence still stands keeps
  working (`bell_mount_ok`) instead of becoming inert BELL_FREE.

## Skipped
- scaffold MED 2 (abandoned pillar cleanup: rescue-as-descent and a per-cell failed-plan counter): not cheap, touches the flight rescue.
- scaffold LOW 4 (grass under dirt), life-fix LOW 3 (meal as PHASE_PLAZA class), look-fix LOW 2/3, ui-114 LOW 2/3: accepted per review.
- guard-fix LOW 3: gear walk note only (runtime by design).

## COMPAT
Main was 44 (lod-world-id); vox-ui-114 and vox-look-fix each bumped 43 -> 44 on an older base. Merged result: 45. The new wire
parts (Station message, Metadata bit 17) are additive and gated by the channel listing / Ui flag, so no packet is changed for
older clients; legacy wall bells still draw as hanging on older clients.
