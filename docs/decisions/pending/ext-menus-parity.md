## D-pending: vanilla_menus parity mode and the scenes of the extension screens

**What.** The visual oracle compares the Rust client with the original, but the Rust client's Options / Video Settings / Controls carry extension entries
(Music & Sounds..., Extensions... with the split last row, the frame rate slider and Rust Graphics..., the render distance slider, the zoom key row). Until now
no oracle scene showed these three screens at all (`screens.py all`: 289/289 before this slice, with EXT-SND / EXT-UI merged).

- `options::vanilla_menus()` (scene key `vanilla_menus=1`, or `MC_VANILLA_MENUS=1`): Options is vanilla's (no Music & Sounds, Done alone at 200 wide), Video
  Settings is vanilla's `VIDEO_OPTIONS` (Anaglyph, Advanced OpenGL, VSync last; the render distance a cycling button again, `Opt::is_float`), Controls lists
  vanilla's fourteen keys at the 24 pitch.
- New scene key `optgui=options|controls|video:<mx>:<my>` (SceneShot opens vanilla's screens with the mouse pinned, as for `respacks=`; the Rust client also
  takes `ext[:<page>]`), `zoomheld=1` (Rust only), `env.<NAME>=<value>` (Rust client's environment only, `screens.py`).
- Oracle scenes `menu_options`, `menu_controls`, `menu_video` (0.000 % against the original with `vanilla_menus=1`), `xui_rain100` (`golden=rain`, weather
  opacity set to 100 explicitly: equals vanilla, 0.000 %). Rust-only (`rustonly=1`): `xui_options`, `xui_options_sounds`, `xui_controls`, `xui_video`,
  `xui_sounds`, `xui_ext_hub|gameplay|graphics|performance|world|flight`, `xui_rain50`, `xui_zoom`.

**Fixes the scenes showed.** Controls with the zoom row (fifteen keys) pushed Done below the 240 high screen and showed the label `key.zoom`: the rows use a
22 pitch when there are fifteen (Done fits), the label is "Zoom". Not touched in the vanilla mode.

**Found, not fixed.** A world at `x=spawn y=spawn+10 pitch 12` (seed 13, `explore` world, viewDistance 0) differs from the original by 1 to 2 levels in a few
(< 0.003 %) pixels near the horizon even with no screen open: a latent world-render difference, not a menu one (the menu scenes use the packs world instead).

**Alternatives.** Hiding the entries by an option the player sees (rejected: a hidden setting that changes the menus is worse than an env/scene flag).
Making the Rust-only layout the oracle's reference (rejected: parity is against the original jar).
