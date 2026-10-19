# CROSSROADS fog: presets and a custom fog curve (VK-FOG)

**Question.** Which fog do you want? Vanilla's, OptiFine-style presets (`off`, `0.8`, `0.6`, `0.4`, `0.2`: where the fog starts as a share of where it ends),
or your own curve (distance from the player to the end of the render distance, against fog amount 0 to 1)? Nothing changes by default
(`fog_mode=vanilla`); this is a choice of look, not a fix. The graphical curve editor comes with the VK-UI page; for now the curve is a line of text.

**Scene.** `tools/screens/scenes/fog_landscape.txt` (Rust-only, the saved world of `explore`): an open landscape, render distance 16
(`viewDistance=0`), noon, clear, 854 x 480, Vulkan renderer (RTX 4060 Ti, validation layer on: 0 errors, 0 warnings in every picture).
Pictures: `docs/reports/vk-choices/fog/<name>.png` (not in git; made by `python -I tools/scripts/vk_fog_shots.py --validation`).

| picture | options | what you see |
|---|---|---|
| `vanilla_gl.png` | GL renderer, defaults | the reference (vanilla's fog: starts at 0.25 x 256 = 64 blocks, ends at 256) |
| `vanilla.png` | Vulkan, defaults | the same fog; pixel-identical to main's Vulkan frames (see below) |
| `off.png` | `fog_mode=preset`, `fog_start=off` | no fog over the render distance: the landscape is sharp to its edge |
| `0.8.png` | `fog_start=0.8` | fog starts at 205 blocks: thin |
| `0.6.png` | `fog_start=0.6` | starts at 154 blocks |
| `0.4.png` | `fog_start=0.4` | starts at 102 blocks |
| `0.2.png` | `fog_start=0.2` | starts at 51 blocks: the thickest preset, a little thicker than vanilla's 64 |
| `curve_soft.png` | `fog_mode=curve`, `fog_curve=0:0,0.5:0.15,1:0.7` | gentle, straight rise; at the end of the render distance 70 % fog |
| `curve_thick_edge.png` | `fog_curve=0:0,0.6:0.05,0.85:0.5,1:1` | clear to 60 %, then thick near the edge |

Note: the singleplayer server sends 10 chunks, so about 160 blocks of terrain exist behind a render distance of 16 (fog ends at 256); the presets
differ most where the world is loaded to the fog's end (a server with a larger view distance, `server_view_distance` in the launcher).

**Numbers.** Share of pixels that differ from `vanilla.png` (the terrain is every differing pixel, the sky is identical): `0.8` / `off` / `0.6` / `0.4` /
`0.2` 38.58 % each (every terrain pixel is more or less fogged), the curves 38.5 %. Frame time: the presets are the same linear fog with other
numbers (no cost); the curve mode adds one 15-step loop per fragment in the terrain, particle and emulator shaders, in curve mode only (the other modes' shader paths are
unchanged). Not measured (the scene runs are single screenshots).

**Recommendation.** Keep `vanilla` as the default. `0.2` is the preset closest to vanilla but a little thicker (vanilla is 0.25); the thinner
presets show more of the landscape. The curve mode is for fine taste (for example 70 % at the edge, or thick only near it).
GL renderer: presets work exactly (a linear start / end); the curve is Vulkan-only (GL draws vanilla fog in curve mode).
