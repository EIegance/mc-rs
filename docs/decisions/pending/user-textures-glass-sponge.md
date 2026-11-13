# User textures: stained glass, sponge (2026-11-11)

- **Source kind `user`** in `crates/mc-backports/assets.tsv`: the file is read from `vendor-private/textures/` (a private copy of
  `.gib/Textures/`, never committed) and copied by `backport_assets.py` to `vendor-private/backports/` like the others; unpinned
  (the user edits them), re-copied when the source changes. Personal packages ship them through `extracted.json` unchanged.
- The `tint:` fallbacks stay: they only name the vanilla sprite used when a file is absent (the game never tinted pixels itself).
- `_pane_top` replaces the pane top strip (same sprite names as before); the glass colours replace the 1.12.2 ones.
- **`_opaque` glass: unused** (user: not for Fast graphics, ignore them). No rows, no wiring; Fast graphics keep their look.
- **Sponge**: `sponge.png` is drawn for the dry sponge (19:0) and its 3D inventory icon only while `bp_sponge` is on and the file is there; `wet_sponge.png`
  replaces the wet sponge texture. Switch off = the vanilla sponge.
- **Tinted glass**: no block, not now (user). The files are unused.
