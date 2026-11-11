# User textures: stained glass, sponge (2026-11-11)

- **Source kind `user`** in `crates/mc-backports/assets.tsv`: the file is read from `vendor-private/textures/` (a private copy of
  `.gib/Textures/`, never committed) and copied by `backport_assets.py` to `vendor-private/backports/` like the others; unpinned
  (the user edits them), re-copied when the source changes. Personal packages ship them through `extracted.json` unchanged.
- The `tint:` fallbacks stay: they only name the vanilla sprite used when a file is absent (the game never tinted pixels itself).
- **`_opaque` glass** is wired as the Fast-graphics look of stained glass (block 201 only), by analogy with `leaves_*_opaque`:
  with Fast graphics the block goes to the solid pass with the opaque sprite and no connected-texture tiles. Needs all 16 files;
  Fancy graphics, panes and the item icons keep the translucent textures. If the user meant something else (a setting of its own, the GUI icon),
  say so; the sprites are stitched either way.
- `_pane_top` replaces the pane top strip (same sprite names as before).
- **Sponge**: `sponge.png` is drawn for the dry sponge (19:0) and its 3D inventory icon only while `bp_sponge` is on and the file is there; `wet_sponge.png`
  replaces the wet sponge texture (the wet sponge block exists, 19:1). Switch off = the vanilla sponge.
- **Tinted glass**: no block exists, so nothing was added (`tinted_glass*.png` are copied nowhere). Question for the user: add a tinted glass block?
