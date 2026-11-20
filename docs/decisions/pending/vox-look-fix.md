# vox-look-fix (playtest 0.7.16 items 11-14)

Decisions made without the user (closest to the brief):

- **11 Guard arms.** The guard's two separate arms are 12 px long like a player's (the 4x8x4 sleeve of the folded arms' texture patch and a 4x4x4 forearm that reuses
  the sleeve's rows 30..34; the villager sheet has no pixels for a 12-tall arm, so the forearm is sleeve-coloured, no skin hands; the user's own textures can add
  them later). The armour layers' arms are the biped's 12 px; the held weapon's hand is the player's (`HAND_Y`, 7/16).
- **12 Arm limit.** `vox_show::clamp_arms_x(arms_x, head_pitch)`: the cross bar of the folded arms (the 8x4 piece that is as wide as the head) is turned against
  the head box (2-D separating-axis test in the y/z plane, gap 0.25 px) and a pose that would put it in the head is lowered to the highest clear pitch, never below
  the vanilla fold (-0.75) and never touching poses that are not raised past it. It depends on the head's actual pitch (look + the pose's bow), so it is one rule for every
  activity (celebrate, ring, surrender, throw, alarm, fishing cast, work strokes, meal), adults and babies. Side effect: the raised-arm poses stop at about 100 degrees
  (the head level) instead of straight up; the nose is not part of the test (the vanilla fold touches it when the head bows).
- **13 Held tools.** A long diagonal tool (what `equipment_render::wielded` says: hoe, rod, pickaxe, sword, shovel, axe, stick...) is gripped with its handle end at the
  front of the folded arms' cross bar where the hands meet (translate (0, 4/16, -1.6/16) in the arms' frame, no extra drop), scaled 0.5 (0.8 of a player's 0.625) and turned
  -110 / 30 degrees (the player's -100 / 45 leant out so the blade is not edge-on to the face), so it follows the arms' strokes. Round 1 had it 3 px below the hands and
  too big (user feedback 2026-11-19). Flat items (ingots, books, map, potion, porkchop, leather, brick, arrow, shears) keep the flat sprite, unchanged.
- **14 Bell.** The wall form (metadata 2..=5, a bell on a fence's side) is no longer placed, drawn or boxed. A click on a block's side gives the hanging form when
  there is a block or fence above the bell's cell, else the floor form (inert, as before). A bell of an older world in the wall form is converted the first time it is
  looked at (`bell_functions`, a ring, the POI scan) or a neighbour changes: under a block above, else a fence arm is added over it (and the top of its own fence post)
  so it hangs, else it stands on the floor; the metadata value itself is the version (2..=5 = old). Until converted it is drawn and boxed as hanging. The conversion is
  lazy, like the earlier floor-bell migration (no chunk-load scan). Hit box: the client's selection box did not know the bell (it used the floor bell's box under a
  lifted model); it now uses `bell_shape(meta)`, as the server's ray trace and collision already did. `mc_update::COMPAT` 43 -> 44.

Round 3 (user 2026-11-19): every work item a villager holds is lowered 1.75 model px (`HELD_LOWER`, body frame before the arms' turn, so babies scale it and strokes carry it); meals at the mouth (`in_hands` false) are untouched.
