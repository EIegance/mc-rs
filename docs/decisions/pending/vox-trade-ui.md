# VOX-TRADE-UI (modern trading screen)

- Source art: the modern files are 1.21.7's (`gui/container/villager.png` + the `sprites/container/villager/*` pieces; 1.20.2+ split the old
  `villager2.png`). 1.13.2 has only the old layout, so no 1.14 jar is used. 9 manifest rows (`bp_villager*.png`), setting `bp_vox_blocks`
  (the VOX backports row; no new setting), pinned with `backport_assets.py --pin`. A missing file falls back to the flat panel.
- The panel texture holds the list inset, all slot frames and the arrow; rows have no frame in the modern screen, so the chosen offer only gets a
  dark band (our addition, so the selection is visible). The scroller sprite is fixed 27 px high (modern), no track drawn.
- Progress bar at (136, 16), 102 x 5, none at level 5 (modern). It still shows days towards the next level (VOX leveling is by needs, not XP);
  a level at risk tints it orange. The text line sits under the bar.
- Kept from alpha 1: tabs Trades / Needs / Village over the list, tooltips with "Stock n/m", server Pick (autofill). No packet change, no COMPAT bump
  (no new block / item / packet).
- Texture path `bind_backport`; the screenshot needs the PC GPU and a local build, not taken (see report).
