# CROSSROADS vk-aa: anti-aliasing of the Vulkan world (F2)

**Question.** Do you want the world's jagged edges smoothed (MSAA, or the cheap FXAA filter)? Off is the original's look and the default
(`antialiasing=off`); this is a choice of look and of frame time, not a fix. Vulkan renderer only (the GL renderer is the vanilla-exact one and ignores the key).

**What it does.** `antialiasing` = `off` / `msaa2` / `msaa4` / `msaa8` / `fxaa` (launcher field, in-game Rust Graphics > Renderer row; read at the start).
The world (sky, terrain, entities, particles, the hand) is anti-aliased, the GUI (HUD, menus, the item icons in the hotbar) never: it is drawn after the world
is resolved, into the plain target, as without the option.
- MSAA: multisampled colour + depth targets for the whole world, resolved into the frame before the GUI. The count is clamped to what the graphics card can do
  (the RTX 4060 Ti: 2 / 4 / 8; Mesa lavapipe has 4 only, so 2 and 8 give 4 there). Cut-out terrain (leaves, grass, flowers, panes, fences' alpha texels) uses
  alpha-to-coverage: the alpha test is run at four places inside the pixel and the share that passes becomes the pixel's coverage, so a texel edge gets a soft
  pixel instead of an all-or-nothing one. Texels themselves are not blurred (the pixel art stays crisp; only silhouettes get partial pixels).
- FXAA: the world is drawn single-sampled, then FXAA 3.11 (quality algorithm, sub-pixel 0.75, edge threshold 0.166 / 0.0833) filters it into the frame. It also
  smooths texture-internal edges and so is a little soft overall (about 11 % of the pixels of `aa_cross` change).

**Scenes** (Rust-only, 1280 x 720, Vulkan, validation layer on: 0 errors, 0 warnings in every picture; made by
`python -I tools/scripts/vk_aa_shots.py --validation --check-default --crop ...`; pictures and crops in `docs/reports/vk-choices/f2-aa/`, not in git):
`aa_cross` (the `occl` world: leaves, fences, a slab, stairs, iron bars, a pane, mobs, the stone walls against the sky) and `aa_trees` (forest and grass field of
`explore` to the horizon). Crops (4x, side by side: `off | msaa4 | msaa8 | fxaa`): `aa_cross_crop_leaves`, `aa_cross_crop_fence_cow`, `aa_cross_crop_wall`,
`aa_trees_crop_forest`.

| variant | `aa_cross` pixels differing from `off` | `aa_trees` |
|---|---|---|
| `off` | 0 (byte-identical to main's Vulkan frames, and to `antialiasing=off` spelled out) | 0 |
| `msaa2` | 1.98 % | 13.28 % |
| `msaa4` | 2.99 % | 17.26 % |
| `msaa8` | 3.32 % | 18.20 % |
| `fxaa` | 11.30 % | 14.39 % |

**What you will notice.** MSAA: wall tops, fence rails, mob outlines and the skyline lose their staircase; far forest edges soften (the far leaves flicker less).
Close up, leaf texels stay square. A top face seen exactly edge-on (the top of a leaf block at eye height) can show as a faint one-pixel line that was invisible
without MSAA: it is real geometry that now covers some samples. FXAA: similar smoothing of silhouettes, slightly softer textures, no extra memory.

**Frame rate** (RTX 4060 Ti, Vulkan, bench world 4242, view 10 chunks, render distance Far, medians of 5 interleaved rounds with `perf_ab.py`; the machine was
shared and noisy, so differences under about 10 % are noise; GL for scale):

| | spin avg fps | spin 1 % low | fly avg fps | fly 1 % low |
|---|---|---|---|---|
| GL | 698 | 182 | 609 | 158 |
| Vulkan `off` | 809 | 221 | 720 | 198 |
| `msaa2` | 769 | 206 | 684 | 188 |
| `msaa4` | 702 | 184 | 663 | 176 |
| `msaa8` | 533 | 172 | 573 | 159 |
| `fxaa` | 835 | 226 | 723 | 191 |

MSAA 4x costs about 10 to 15 %, 8x about 25 to 35 % at this load (the bench is CPU-light, so the GPU's extra work shows); FXAA is free within the noise.
Memory: the multisampled targets are one set shared by the frames in flight, 8 bytes per sample per pixel (about 66 MB at 1080p with 4x, 530 MB at 4K with 8x).

**Recommendation.** Keep everything off by default (vanilla look). `msaa4` is the best look for the cost; `fxaa` is the choice when frame time or memory matter and a
slightly soft picture is fine. Not done: alpha-to-coverage for entities, particles and the GL-emulated cut-outs (item sprites, `terrain_path=emulated`): they are
multisampled (polygon edges smoothed) but their alpha test stays hard; read-backs in the middle of the world (`glReadPixels` / `glCopyTexSubImage2D` between
`world_begin` and `world_done`) see the resolved picture so far (MSAA) or the unfiltered one (FXAA): the client makes none; SMAA (F3) and TAA (F4) use the same bracket.
