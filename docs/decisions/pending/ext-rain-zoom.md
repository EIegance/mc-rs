## D-pending: EXT-RAIN weather_opacity and EXT-ZOOM zoom key (two client extensions)

**What.** Two options, both not vanilla, both default to vanilla's picture.
- `weather_opacity=0..100` (default 100): scales the alpha of the rain and snow quads (`EntityRenderer.renderRainSnow`, `weather.rs`).
  The splash particles (`particles/rain.rs`) are not touched. 100 % passes `w.rain` through unchanged (same bits), so the default
  picture is the vanilla one. Both renderers: the Vulkan renderer draws weather through the GL emulator, the same function.
  In-game: Rust Graphics > Fog > Rain and Snow slider (on the Fog page: the Details page is full, a seventh row would reach Done). Launcher: Extensions > Weather and zoom. Live in-game (`current()` is read per frame).
- `zoom_key=on|off` (default on) and a zoom key `key.zoom` (default C, LWJGL 46, the last of the controls): while held and no screen is
  open, the world's FOV (`camera_fov`, `fov_changed` only) is divided by 4 and the mouse look is multiplied by 1/4 (`zoom.rs`).
  In-game: Options > Controls, a `Zoom: ON/OFF` button after the keys, live. Launcher: Extensions > Weather and zoom.

**Why these shapes.**
- The zoom key is a key binding, so it lives in `options.rs` like the others (`key_key.zoom:46` in options.txt). Vanilla's
  `GameSettings.loadOptions` ignores an unknown `key_` line, so the original tolerates it (it would drop it on its own save; the
  Rust client writes options.txt itself, so nothing is lost).
- The on/off and the weather alpha are picture settings, so they live in `rust-graphics.txt` (`gfx_options.rs`), like every other extension.
- Only the world's FOV is zoomed, not the hand's projection: a zoomed hand would grow four times. `rod_fix.rs` already handles a
  narrower world FOV for the fishing line.

**Alternatives considered.**
- Mouse factor: OptiFine scales the mouse while zooming; the exact OptiFine constant was not checked against its source here. Used the
  FOV ratio (1/4), which keeps the angular speed in proportion to the view. Easy to change in `zoom::mouse_factor`.
- Smooth camera while zooming: not implemented (the brief allowed it off). The mouse is not smoothed.
- Storing the zoom key in rust-graphics.txt instead of options.txt: rejected, a key binding belongs with the other bindings.

**Vanilla deviation at the defaults (flagged).** The Controls screen has one more row: 15 keys plus the zoom button. Done moves down
by one row (`height / 6 + 24 * ((keys + 1) / 2)`, which is 168 for vanilla's 14 keys, so the vanilla layout is unchanged in its place).
The zoom key's label is "Zoom" (the game's own lang files have no `key.zoom` entry, and a missing key translates to itself).

**Evidence.** Client and launcher `-p` run on aws: 985 passed, 0 failed. aws `remote.py test`: `-k zoom` 3 passed; `-k rain` 139 passed (rain alpha, the slider, the weather option); `-k sample` 9 passed (launcher and client sample file, both lines); the launcher's `-k graphics` run failed only on the sample file, fixed and re-run. The default scene is identical by construction (`rain_alpha(r, 100)` returns `r` bit for bit; the FOV and the mouse multiply by exactly 1 when not zoomed); the PC scene check is left to the coordinator's land. Not oracle-tested: these are client extensions, not vanilla behaviour.
