# backports-audit-fixes (2026-11-25): the 3 should-fix items of backports-audit-1125

- S1 boats: while a driver's client reports (`bp_drive > 0`) the server still runs the block-collision half of `Entity.move`
  (`move_tail`: tripwire, wooden plates, buttons, cactus, fire, portals) from the position the client put the boat at, then
  `boat_move_after`. No move, so no fight with the client's prediction. The rider's fall damage stays the client's business
  (the server never saw the fall), as before.
- S2 floor buttons: a client only knew the `FloorButtons` bit, so a world that kept its floor buttons with the switch off
  (`bp_mounts_used`) drew and targeted them with the default box. Announcing the FloorButtons bit would also make the client
  predict placing them, so instead a new bit (26, `mc_backports::MOUNTS_USED_BIT`, no Feature) of the `MCRS|Ext` v2 flags says
  "this world has floor buttons". The client copies it to its world (`bp_mounts_used`, so targeting is flat) and to
  `render::floor_buttons_kept()` (so the mesher draws flat). A world without floor buttons and the switch off is 1.6.4's as before.
  Old clients ignore the bit. `mc_update::COMPAT` 53 -> 54 (announcement bit).
- S3 jukebox: the end time of a running song is saved in its chunk (`MCRS.Jukebox`: `{V: 1, Songs: [{P, End}]}`; P is the packed
  cell as for `MCRS.Cross`) and `insert_chunk` rebuilds `jukebox_play` from it. I used the chunk, not the `RecordPlayer` block
  entity, so the entity variant (matched in ~15 places) stays unchanged. Old chunks have no tag: no song, as before. An unknown V
  reads as none. The entry is dropped on stop / end, and not written where no jukebox is.
