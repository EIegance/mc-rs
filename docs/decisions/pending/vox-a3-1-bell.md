# VOX A3-1 Bell block (216) - decisions

Branch base: acb6ba25d (workstation render/collision fixes) + barrel-plain + the alpha-3 audit. COMPAT 31 -> 32 (a new block id).

1. **Q3 (pending the user's answer): implemented the audit's recommendation (a).** A hit or right-click rings the bell (`bp.bell.ring`, volume 2, fixed pitch,
   no Random draw). With the overhaul on: a hostile in the village -> `vox_alarm_look` (the alarm, any time of day); else by day -> a gather (show kind
   `CALL` = 6, 600 ticks, window 0..13000) that only the villagers whose own bell is the rung one join; a running director show is not replaced; night with no
   hostile -> sound only. `CALL_TICKS` is a constant in `world/vox/bell.rs` until A3-0 adds `bell.call-ticks`. Answer (b) = delete the CALL branch.
2. **Textures**: the modern 1.21.7 *block* files `bell_top/side/bottom.png` (manifest rows `vox_bell_*`, fallback `sprite:gold_block`), not the entity
   `bell_body.png`: that one is a 32x32 entity-UV sheet, the block files are the same bell pixels cut for the block atlas. The bell is drawn 1:1 (lip 8x2x8, body 6x7x6
   pixels, 9 px tall) with the sprite cropped per part (`client::vox_blocks::BELL_PARTS`), no hanging frame. In a slot it is drawn 1.5 times as big.
3. **Shape**: one box 8x9x8 pixels (`BELL_SHAPE`) for the collision and the selection. Not supported-by-floor: the bell does not pop off when the block under it goes
   (modern's floor bell does); a later slice if wanted. No ring animation (only the player's arm swing of the click).
4. **Recipe** (modern has none, bells are found in villages): a stick over 3 gold ingots over 2 (`. S . / G G G / G . G`). Hardness 5, harvested with any tool.
5. **Kit**: one bell on the middle of the well's roof (local x 2, y 16, z 2, on the cobblestone slab), only with the overhaul and `bp_vox_blocks` on; no Random draw
   (tested: the vanilla Random state after the well is the same on/off).
6. **Fallbacks table (F1) - NOT DONE HERE, needed at the integration**: this branch's base predates `mc-core/src/fallback.rs` (main, COMPAT 32). Add the rows
   `bf(216, "bell", <since = the COMPAT of the build that has the bell>, 41 /* gold block, `vox_blocks::BELL_STAND_IN` */, Meta::Zero)` and the matching `itf(216, ...)`
   next to the guard post's, and bump `COMPAT` to 33 on the merge (this branch took 32, which main's fallbacks used). The completeness tests will name it.
7. Sound category `bp.bell.` = Blocks. The alarm ringer / funeral tolls in `events.rs` still play `note.pling` (A3 package for the show sounds).
