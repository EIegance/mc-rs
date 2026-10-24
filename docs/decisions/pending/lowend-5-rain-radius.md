## D-pending: LOWEND-5 (= SOD-21) `rain_radius`: the Fast column radius for rain and snow under fancy graphics

What: key `rain_radius = fancy | fast`, label "Rain", page Low-End (registry row, `Both`, Live, env `MC_GFX_RAIN_RADIUS` / `MC_OPT_RAIN_RADIUS`),
default `fancy` = vanilla. With fancy graphics and `fast`, `weather::render_snow_and_rain` uses the Fast column radius 5 (11 x 11 = 121 columns)
instead of 10 (21 x 21 = 441). The radius is `weather::column_radius(fancy, fast_rain)`; vanilla's twin `var16 = 5; if fancy { 10 }` (set twice,
`GameRenderer.java:1075-1086`) is that function with the option off. Only the draw reads it: `tickRain` (the splash particles, the sound) keeps
`fancy` and its draws, the draw's `JavaRandom` is local and reseeded per column, so no other random stream moves.

Wiring: `GfxOptions.fast_rain` (`gfx_options.rs`: resolve, `entry`, `file_order`, `fast_rain()` reader, so the in-game edit and the file poll apply
at once, no restart), registry row in `mc-settings` (hint is one short sentence, hints come from the registry), `gfx_rows::FOG` row after
"Rain and Snow" for the old Rust graphics screens (SET-3 replaces them from the registry), graphics sample file. The launcher's Extensions tab
reads the registry; `launcher/ext_store_tests.rs` lists the key as newer than launcher.json (`NOT_IN_LAUNCHER_JSON`).

Why: the weather fill is 47 % of the `rain` frame on a desktop GPU and ~9 ms on an iGPU (SODIUM_GAPS row 7).

Alternatives: a smaller radius than vanilla's Fast 5 (a new look; rejected, vanilla's own Fast is the known picture); changing `tickRain` (would
change the splashes and the sound, which stay vanilla).

Evidence:
- Default `fancy`: `screens.py all rain xui_rain100 xui_rain50` -> `SCREENS OK 3/3`, rain and xui_rain100 0.000 % (max 0).
- Option on: the Rust-only scene `tools/screens/scenes/xlow_rain_fast.txt` (`golden=rain`, `env.MC_GFX_RAIN_RADIUS=fast`) differs from `rain` in
  23.8 % of the pixels (the streaks are fewer and, since the alpha falloff divides by the radius, nearer ones are more solid).
- Unit tests: `weather::tests::the_column_radius_is_vanillas_unless_the_fast_rain_option_is_on`, `gfx_options::tests::rain_radius_is_fancy_until_fast_is_asked_for`,
  the registry/code key lists and defaults (`settings_registry_tests`).
- Bench `tools/scripts/rain_radius_bench.py` (scene `rain`, offscreen `MC_SCENE_FBO=1`, `MC_GPU_TIMER=1`, `MC_GPU_PASS=1`, medians of 5 rounds with the
  two variants interleaved; 3 other `mc-client` processes ran all the time, the 5 rounds agree within 1 %). `#g_l_weather` GPU ms / whole-frame GPU ms:

  | renderer, size | fancy | fast | weather |
  |---|---|---|---|
  | GL 1080p | 0.183 / 0.544 | 0.092 / 0.452 | -50 % |
  | GL 4K | 0.711 / 1.303 | 0.361 / 0.953 | -49 % |
  | Vulkan 1080p | 0.182 / 0.314 | 0.092 / 0.224 | -49 % |
  | Vulkan 4K | 0.726 / 1.109 | 0.375 / 0.754 | -48 % |

  The weather CPU lap falls by 60-70 % (GL 4K 0.083 -> 0.030 ms). The GPU win is about half, not the spec's 73 %: the 321 columns left out are the
  far ones, which cover few pixels; the near columns, which dominate the fill, are drawn either way. On a fill-bound iGPU the saving is roughly half of the
  weather share (the spec's ~9 -> 2.5 ms was a column-count estimate; expect ~9 -> ~4.5 ms).
