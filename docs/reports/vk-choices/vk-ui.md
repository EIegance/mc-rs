# CROSSROADS vk-ui: where the "Rust Graphics..." entry sits (VK-UI)

**Question.** Video Settings has fourteen buttons in seven full rows and Done below them, so a new entry has no free slot. Where should the one button
that leads to the Rust client's own graphics screens sit? (Your rule: nothing about them is visible until you go one level below Video Settings.)

**Options.**

| | where | picture |
|---|---|---|
| A (built, provisional) | right of Done, same row (100 px wide; "Rust..." on a very narrow screen) | `docs/reports/vk-choices/vk-ui/video.png` |
| B | the top right corner of the screen | not built |
| C | replace nothing, add a small round icon button like the language button of the title screen | not built |

A leaves every vanilla button exactly where it was (the picture differs from vanilla's Video Settings in that one button only). It is the cheapest
change to undo. B and C keep the Done row vanilla too, but a corner button is easy to miss and an icon needs art we do not have.

**Pictures** (not in git, made by `python -I tools/scripts/vk_ui_shots.py`, 854 x 480, the GL renderer, the saved world of `explore` behind the screens; the mouse is
parked on a button so its hover text shows): `video.png`, `hub.png`, `renderer.png`, `performance.png`, `particles.png`, `details.png`, `lighting.png`,
`fog.png`, `distance.png`, `curve_gl.png`; with a Vulkan client (`--vulkan-exe`) also `renderer_vk.png`, `fog_vk.png`, `distance_vk.png`, `curve_vk.png`
(the world behind the editor drawn with the sample curve `0:0,0.25:0,0.6:0.35,0.85:0.8,1:1`).

**Recommendation.** Keep A.
