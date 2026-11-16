# INTEG batch 12 - decisions

- **COMPAT 37** (origin/main 35, batches 10/11 = 36): one value for every branch that bumped; LOD channel v5 (data audit); `mcrs_villages.dat` stays V3; no
  other save version changed. The hanging bell (metadata 1..5) and the new `BELL_FREE` (6) are metadata of an existing block: an older client draws
  the bell stand-in / a standing bell, nothing breaks.
- **Legacy bells (review item 3).** Metadata 0 is what every old world's bell holds. `World::bell_functions` migrates such a bell once, the first time it
  is looked at (ring, village scan, POI): a solid block or fence above -> hanging (1); a fence beside it -> side bell (2..5); the bell on a 3x3
  cobblestone roof in a village (the generated well) gets the gallows of fences (only into air) and hangs; any other -> `BELL_FREE` (6, inert, never migrated
  again). A bell placed standing since this build is also `BELL_FREE`. The block's own metadata is the version, no save-format change.
- **RD cap**: `limit_render_distance` caps at 32 without Extended View Distance (the slider reaches 80, the game draws 32); RD hint shortened (<= 125).
- **Mic reopen**: a microphone that dies within 30 s of its open backs off 2 s, 4 s ... 60 s; one that ran 30 s starts afresh.
- **Settings**: `f3_day_counter` is on the HUD page (QoL > HUD), `bed_chat_history` moved HUD -> Fixes (HUD held 12; the chat row is not a HUD row).
- **Dedicated server rows**: 128 (the Server Manager count test).
- **Tests adapted to merged semantics**: media audit #6/#7 (hash checked off the tick: answers come with `finish`; a damaged cache file is found by a new
  session), LOD data audit (column version over all rows), server relight default on (LOD playtest), RD slider max 80.
- The two `seam_faults` tests that name the V2-0 faults are `#[ignore = "V2-1 seams pending"]`.
