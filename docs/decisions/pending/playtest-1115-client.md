# Playtest 1115 client items (M1 RD 80 visible, M6 modern spectator, M8 dynamic light curve)

## M1 Render distance 80
- How a player reached 80 before: Vulkan renderer + the toggle "Extended View Distance" (World > Simulation page, `extended_view_distance`,
  NextWorld) raised the Render Dist. slider from 32 to 80; the toggle was hidden away from Video Settings.
- Now: the Vulkan Render Dist. slider (Video Settings and Graphics > Rendering) always spans 2..80 (`gfx_options::range_for`). What the game draws is
  still `limit_render_distance` (32 until Extended View Distance is on), so off = what it was. The label tells the truth
  (`rd_state::cap_label`): "32 chunks (Extended View off)" when the slider asks more than 32 with the option off; "N chunks (server max)" when a
  server is seen to send fewer chunks than the slider (served radius as observed, `rd_state::served_radius`). Single player: no suffix from the server.
- Decision: the label shows the effective distance, the slider knob stays at what was asked (file value kept: turning the option on later gives it).
- Not done: a client with the option off on a server that allows 80 still draws 32 (the option is the client's limit too).

## M6 Spectator
- Single-player/remote clients: `raycast` returns None for a spectator (no outline, no crack, nothing to pick); the held attack button no longer mines
  (`button_holds_mining`). Server already dropped the packets (tests/spectator.rs). No setting: user decision "it is a bug".

## M8 Dynamic light curve
- Below 100 % the point lights follow `(r + bonus) * (e^(-k x) - e^(-k)) / (1 - e^(-k))`, x = distance / r, r = the level lowered as before (the old
  reach). bonus = 0.75 * the dropped levels (50 %: centre 13.2 vs 10.9 before), k = 2.5 * (1 - strength). 100 % bit for bit the old line, 0 % none.
  Constants `CURVE_KEEP` / `CURVE_K` in `dyn_lights.rs`: tune there. Cones (helmet) stay unscaled lines.
- GPU: the pass block's `dyn_count.w` carries (bonus, k) packed (1/256, 1/4096); no new uniform; per vertex one exp per point light in range when set.
