## D-pending: EXT-ZOOM2 (zoom amount, easing, wheel, hide) and EXT-DEPTHFOG (depth fog slider)

What: two client QoL extensions, both keys of `rust-graphics.txt`, both live (no restart), each with an in-game row and a launcher setting
(Extensions tab: "Weather and zoom" and "Fog"). Rows have no hover text (user: labels short, no hint text).

Keys and defaults (every default is today's behaviour):
- `zoom_amount=2..10` (4: the old FOV/4 and mouse/4), `zoom_easing=on|off` (off), `zoom_easing_speed=1..10` (5), `zoom_scroll=on|off`
  (**off**), `zoom_hide=nothing|crosshair|hud|both` (nothing). In game: Options > Video Settings > Rust Graphics > Zoom (also the
  `zoom_key` toggle, which had no in-game button); launcher: "Weather and zoom".
- `depth_fog=0..100` (100 = vanilla). In game: Fog page, between Fog Start and Rain and Snow; launcher: Fog section above Fog distance.

How:
- Zoom (`zoom.rs`): `ZoomState` holds the divisor, whether the key is held and the wheel's amount. The glide is exponential in ln(divisor) with
  the rate `2 * speed` per second from real time (`Game::set_zoom` measures the frame gap), so it is frame-rate independent (two half
  steps equal one step; tested). Speed 5 has a 0.1 s time constant. Without easing the divisor is the target at once, so the defaults give
  the same bits as before (`fov / 4.0`, mouse `1.0 / 4.0`). A scene lands the glide at once.
- Wheel: with the key held and `zoom_scroll` on, `route_wheel` sends the notches to the zoom (+1x per notch, clamped 2..10) and the
  hotbar does not hear them; letting go forgets the amount, so the next zoom starts at `zoom_amount`. With scroll off (default) the wheel
  stays the hotbar's even while zoomed, as today. Chosen off by default because the brief asked for today's behaviour exactly.
- Hide: `crosshair` skips the crosshair quad; `hud` skips the hotbar, items, status bars, experience / jump bar, boss bar and the held
  item's name; chat, F3 and the vignette/pumpkin/portal overlays stay. Applies while the key is held.
- Depth fog (`depth_fog.rs`): vanilla's `setupClearColor` multiplies the fog colour by `(y * fogSize)^2` below 1 (fogSize 1/32, 1 in a flat
  world). The option pulls the term `y * fogSize` towards 1 by the share left out; 100 passes it through untouched (the colour is the same
  bits, tested against a verbatim copy of vanilla's block over a y sweep), 0 never darkens. Blindness still fades the same term to black.
  Only this fog-colour darkening is scaled; the sky colour, the void plane and the cell-light `fogBrightness` are untouched.

Alternatives: scroll on by default (rejected: changes today's behaviour); easing in FOV space (rejected: ln space gives equal-looking zoom in
and out); a separate fog colour for 0 (rejected: the term is the one place vanilla does it).

Evidence: unit tests in `zoom.rs`, `depth_fog.rs`, `gfx_rows.rs`, `gfx_options.rs`; launcher sample-file tests; Rust-only scenes
`xui_depthfog0` / `xui_depthfog100` (camera at y -5, below the world: the horizon band of the sky is lit at 0 and black at 100).
