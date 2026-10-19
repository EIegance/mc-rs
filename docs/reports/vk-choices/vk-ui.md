# CROSSROADS vk-ui: where the "Rust Graphics..." entry sits (VK-UI) - decided

**Question.** Video Settings has fourteen buttons in seven full rows and Done below them. Where does the one button that leads to the Rust client's own
graphics screens go? (Your rule: nothing about them is visible until you go one level below Video Settings.)

**Decision (user, 2026-10-19).** "3D Anaglyph" and "Advanced OpenGL" have no button any more (their options keep their values in options.txt). "Use VSync" moved
to where Anaglyph was (left column, third row), the frame rate slider (`fps_limit`, 10..260 + Unlimited) is where Advanced OpenGL was, "Rust Graphics..." is the
bottom right button, Done is vanilla's, and the render distance is a slider (OpenGL 2..16 chunks, Vulkan 2..32) instead of the Far / Normal / Short / Tiny button;
the nearest preset goes to options.txt `viewDistance`, the exact number to rust-graphics.txt (`render_distance` with Vulkan, `render_distance_gl` with OpenGL, none
for a preset's number). The vanilla Performance button stays: the frame rate slider overrides it while it is set (left end = no `fps_limit` = Performance decides),
and pressing Performance clears the override.

**Pictures** (not in git, made by `python -I tools/scripts/vk_ui_shots.py`, 854 x 480, the saved world of `explore` behind the screens, the mouse parked on a button so its
hover text shows): `video.png`, `video_rd.png`, `video_fps.png`, `video_vk.png`, `hub.png`, `renderer.png`, `performance.png`, `particles.png`, `details.png`, `lighting.png`,
`fog.png`, `curve_gl.png`; with a Vulkan client (`--vulkan-exe`) also `renderer_vk.png`, `fog_vk.png`, `curve_vk.png`.
