# VK9 native terrain: look and first FPS numbers

Tool: `python -I tools/scripts/vk9_terrain.py all` (client `--features vulkan`, `MC_GFX_RENDERER=vulkan`, offscreen target, validation on). The Vulkan frame holds the terrain
only (no sky, entities, GUI), so only the pixels the terrain drew (not magenta in a `MC_VK_CLEAR=ff00ff` run, eroded by 1 px) are compared with the vanilla golden
(`oracle/golden/screens/<scene>/vanilla.png`). The goldens' crosshair / hotbar / hand / entities count as differences (upper bound).

PC (RTX 4060 Ti, validation layer 1.4.357 via `VK_LAYER_PATH`): every scene `validation 0 errors, 0 warnings`.

| scene | terrain px | cover % | mean abs diff | px > 16 % | px > 48 % | largest cluster > 48 |
|---|---|---|---|---|---|---|
| plains | 235022 | 57.3 | 0.12 | 0.415 | 0.221 | 311 |
| forest | 264279 | 64.5 | 0.04 | 0.100 | 0.015 | 4 |
| explore | 407256 | 99.4 | 0.06 | 0.188 | 0.017 | 9 |
| water | 388889 | 94.9 | 0.06 | 0.161 | 0.026 | 12 |
| view_water (whole frame) | 407256 | 99.4 | 4.92 | 0.130 | 0.000 | 0 |
| occl_caves | 403486 | 98.4 | 0.07 | 0.201 | 0.000 | 0 |
| occl_glass | 236013 | 57.6 | 0.75 | 1.674 | 1.026 | 264 |
| occl_corner | 300121 | 73.2 | 0.15 | 0.348 | 0.186 | 174 |
| occl_window | 325208 | 79.3 | 0.13 | 0.307 | 0.189 | 543 |
| tnt_cave | 407256 | 99.4 | 1.11 | 1.185 | 0.894 | 3628 |
| forest_noao | 264279 | 64.5 | 0.04 | 0.098 | 0.016 | 4 |
| water_noao | 388889 | 94.9 | 0.07 | 0.170 | 0.028 | 12 |

Lavapipe (GCP, Xvfb, validation layer; the six scenes whose goldens the VM holds), `validation 0 errors, 0 warnings` each:

| scene | terrain px | mean abs diff | px > 16 % | px > 48 % | largest cluster > 48 |
|---|---|---|---|---|---|
| plains | 235016 | 0.15 | 0.429 | 0.221 | 310 |
| forest | 264285 | 0.09 | 0.133 | 0.013 | 4 |
| explore | 407256 | 0.14 | 0.229 | 0.019 | 9 |
| water | 388894 | 0.16 | 0.164 | 0.025 | 12 |
| view_water | 407256 | 4.95 | 0.142 | 0.000 | 0 |
| tnt_cave | 407256 | 1.18 | 1.186 | 0.894 | 3628 |

The large figures are what the Vulkan frame does not draw yet: occl_glass (villager, zombie, ... in the row of blocks), tnt_cave (the primed TNT and its flash), plains (the far
trees against the sky: silhouette). view_water's mean is the water overlay of the HUD pass, which is missing (only 0.13 % of the pixels are over 16).
Fog distance: radial (the golden's `GL_NV_fog_distance` look). With planar fog `plains` is mean 4.78 / 5.0 % over 48.

Side-by-side PNGs (golden | Vulkan | difference; git-ignored): `occl_glass.png`, `tnt_cave.png`, `plains.png` (the worst three), and one per scene in this folder.

FPS (`perf_bench` spin / fly, bench world seed 4242, view 10, 1280 x 720, `MC_UNCAPPED_FPS=1`, perf-layer build, 3 interleaved rounds, medians). **The Vulkan frame is the
terrain only** (no sky / entities / GUI / particles), the GL frame is the whole game: the rows show the terrain path's head-room, not a like-for-like gain.

| renderer | phase | avg fps | 1 % low fps | main-thread CPU ms / frame |
|---|---|---|---|---|
| GL | spin | 546 | 134 | 0.99 |
| Vulkan terrain only | spin | 1339 | 230 | 0.65 |
| GL | fly | 633 | 138 | 1.05 |
| Vulkan terrain only | fly | 1098 | 202 | 0.89 |
