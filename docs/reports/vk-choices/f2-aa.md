# CROSSROADS vk-aa: anti-aliasing of the Vulkan world (F2 + F3)

**Question.** Do you want the world's jagged edges smoothed, and with which method? Off is the original's look and the default; this is a choice of look and of frame time, not a fix.
Vulkan renderer only. One row on the Video page: `Anti-Aliasing: Off / FXAA / SMAA / MSAA 2x / MSAA 4x / MSAA 8x` (`antialiasing`, applies at once, composes with Render Scale).

**What each does** (the world only; the HUD and menus are never touched):
- **FXAA** 3.11: a cheap full-screen filter. Smooths everything, including the inside of textures, so the picture is a little soft.
- **SMAA 1x** (HIGH preset, the reference algorithm): finds edges and blends along their shape; sharper than FXAA, leaves texture detail alone, about 2x FXAA's cost.
- **MSAA 2x / 4x / 8x**: real extra samples. Polygon edges and the alpha edges of cut-outs (leaves, grass, flowers, panes, fences) get partial pixels; pixel-art texels inside a face stay crisp.
  Fixed since the first attempt: no seam lines along atlas sprites (centroid-interpolated uvs), and cut-outs test their alpha per sample instead of a dithered alpha-to-coverage, so leaves keep their shape and nothing shimmers.

**Pictures** (RTX 4060 Ti, 1920x1080, `.gib/new-screens/aa/`, not in git): `aa_trees_1080_*` forest, `aa_glass_1080_*` pane + iron bars + villager, `aa_cross_1080_*` fence, mobs, wall tops;
crops 4x `off | msaa4 | fxaa | smaa`: `*_crop_forest`, `*_crop_leaves`, `*_crop_glass`, `*_crop_fence`, `*_crop_mob`. Off is byte-identical to main's frames (26 scenes).

**GPU cost** (frame GPU ms from `MC_GPU_TIMER`, medians of 3 interleaved rounds, offscreen, scene `aa_trees` forest / `aa_cross`; **noisy: the PC was in use**; this card is fast and the scenes are light, so read the ratios):

| mode | 1080p forest | 1080p cross | 4K forest | 4K cross |
|---|---|---|---|---|
| off | 0.135 | 0.076 | 0.391 | 0.236 |
| FXAA | 0.199 | 0.141 | 0.642 | 0.545 |
| SMAA | 0.242 | 0.192 | 0.898 | 0.887 |
| MSAA 2x | 0.238 | 0.139 | 0.764 | 0.596 |
| MSAA 4x | 0.349 | 0.191 | 1.275 | 1.528 |
| MSAA 8x | 0.838 | 0.512 | 3.514 | 1.606 |

The post filters add a fixed 0.1 to 0.5 ms (FXAA) / 0.15 to 0.65 ms (SMAA) per frame that grows with the pixel count. MSAA's cost is in the terrain pass (the per-sample alpha test of every leaf pixel
reads the atlas once per sample); 8x at 4K is the expensive one. Memory of MSAA: 8 bytes per sample per pixel (66 MB at 1080p 4x, 530 MB at 4K 8x), one set shared by the frames in flight.

**Recommendation.** Keep Off as the default. SMAA for the sharpest cheap result, MSAA 4x for the cleanest edges on a card that can afford it, FXAA for the weakest card. A weak integrated GPU should use Render Scale
plus SMAA before MSAA.

**Not done.** The alpha test of item sprites, entity cut-outs and particles stays per pixel under MSAA (their polygon edges are smoothed). TAA / TAAU (the next slice) will replace FXAA/SMAA for scaled worlds.
