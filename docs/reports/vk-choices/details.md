# CROSSROADS details: which "Details" toggles, and at which defaults?

**Question.** The launcher's "Details (Rust client)" group (VK-D) can leave parts of the picture out of the GL renderer: fog reach, sky, stars, sun and
moon, clouds, animated textures, name tags, beacon beams, plus a frame-rate counter. All default to vanilla (counter off), so the vanilla look is
the provisional answer for every key. Which of them do you want on, and is any default worth changing?

**Options.** Each key: `vanilla` = the default (identical to the original, `screens.py all` 255 of 255 at 0.000 %), `changed` = the key switched.
The pictures are in `docs/reports/vk-choices/details/<key>/{vanilla,changed}.png` (not tracked by git; regenerate each with
`MC_GFX_<KEY>=<value> python -I tools/scripts/screens.py rust <scene>`, then copy `run/screens/<scene>/rust.png`):

| key (value of `changed`) | scene | what changes |
|---|---|---|
| `fog_scale` (0.3) | `vkd_fog` | the fog starts at 0.075 and ends at 0.3 of the render distance: the world fades into the sky colour within ~40 blocks, the clouds vanish into it. Above 1 the fog ends beyond the loaded chunks |
| `sky` (off) | `vkd_sky` | no sky planes, no dark disc / void box under the horizon, no sunrise glow: the whole background is the fog colour; sun, moon and stars still draw |
| `stars` (off) | `vkd_night` | the stars are gone, the moon stays |
| `sun_moon` (off) | `vkd_sky`, `details/sun_moon_night` (`vkd_night`) | the sun (sunset scene) / the moon (night scene) are not drawn |
| `clouds` (off) | `vkd_clouds` | no clouds, whatever the video option says |
| `animated_textures` (off) | `vkd_anim` | water, lava, fire and the portal stand at their first frame (the scene is at animation tick 7); the compass and clock too |
| `name_tags` (off) | `vkd_names` | no names over the players |
| `beacon_beam` (off) | `vkd_beacon` | the beacon keeps its cube, the beam is gone |
| `fps_overlay` (on) | `vkd_fps` | `N fps` at the top left (the number is the live frame rate: never compared) |

**Numbers.** `MC_GFX_BENCH=<key>:200:7` (200 frames x 7 interleaved rounds, median ms per frame, release client on the PC's GPU, two runs agree):

| key | scene | off: calls / to GPU idle | on: calls / to GPU idle |
|---|---|---|---|
| `clouds` | `vkd_clouds` (fancy clouds over the whole view) | 0.186 / 0.353 and 0.191 / 0.362 | 0.395 / 0.600 and 0.389 / 0.598 |
| `animated_textures` | `vkd_anim` (one tick of the atlas per bench frame, i.e. per client tick; the game runs 20 a second) | 0.382 / 0.630 and 0.373 / 0.622 | 0.392 / 0.645 and 0.391 / 0.639 |

Clouds off saves about half of this scene's frame (0.2 ms of CPU calls, 0.24 ms to GPU idle: the fancy cloud layer is a large mesh drawn twice
over). Animated textures cost about 0.01 to 0.02 ms per tick (a few small `glTexSubImage2D` uploads): a saver for slow machines, not for this one.
The other keys skip draw calls (sky, stars, sun / moon, name tags, beacon) or cost nothing (fog); they were not benched.

**Recommendation.** Keep every default at vanilla (the provisional answer; nothing here changes the core look unless you switch it). Worth switching
for speed: `clouds` off (the only one that is visibly cheaper here). `fog_scale` and `fps_overlay` are the ones people reach for most; `sky` off is
a look choice (flat colour background), not a perf one.

**Not vanilla, and notes.** `sky` also covers the horizon's dark disc and the void box (they are drawn below the camera). `vkd_beacon` is the first scene with
a beacon (captured from the original, `screens.py all` includes it at 0.000 % outside the beam's column: the beam turns with `World.getTime()`, which the
viewed world lacks). A rust-only scene takes its time of day from its `golden` world, so the sun look uses the sunset scene.
