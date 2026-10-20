# CROSSROADS vk-mipmaps: mipmapped terrain and anisotropic filtering (F5)

**Question.** Do you want distant terrain to be filtered (mip levels, optionally anisotropic filtering) instead of 1.6.4's single level read with nearest
filtering? Off is the original's look and the default (`mipmap_levels=0`, `anisotropic=off`); this is a choice of look, not a fix. Vulkan renderer only
(the GL renderer is the vanilla-exact one and ignores both keys).

**What it does.** The terrain's block atlas gets a mip chain (1 to 4 levels below the 16 x 16 tiles), made per tile on the CPU: a tile is shrunk on its
own (no neighbour's colour in its levels), colours are weighted by alpha, the alpha of each level is scaled so the same share of the level's area passes
the alpha test as the full-size tile has (leaves, grass, flowers, vines keep their coverage and do not vanish), the colour under transparent texels is
filled in (no dark fringes). The terrain shader also keeps every minified lookup inside its tile, so two neighbouring sprites never bleed. Magnification
stays nearest (close up it is the same pixel art); minification is linear between texels and between levels. `anisotropic=2|4|8|16` (needs levels) keeps
ground and walls seen at a shallow angle sharp instead of blurred.

**Scenes** (Rust-only, saved world of `explore`, 1280 x 720, Vulkan, validation layer on: 0 errors, 0 warnings in every picture; made by
`python -I tools/scripts/vk_mip_shots.py --validation`; pictures `docs/reports/vk-choices/f5-mipmaps/<scene>_<variant>.png`, not in git):
`mip_far` (a swamp: grass field, forest and water to the horizon, farthest render distance) and `mip_close` (the camera turned down onto the leaves and vines
of a tree a few blocks away).

| variant | options | picture |
|---|---|---|
| `gl` | GL renderer | the vanilla reference |
| `off` | defaults | pixel-identical to main's Vulkan frames (12 terrain scenes compared file by file) |
| `l2`, `l4` | `mipmap_levels=2` / `4` | far foliage and ground smooth instead of speckled; 4 levels reach the last bit of shimmer |
| `l2_af16`, `l4_af16` | plus `anisotropic=16` | the same, with the ground at a grazing angle sharper (about 5 % of the pixels differ from the same levels without) |

Share of pixels that differ from `off`: `mip_far` l2 31.8 %, l2_af16 27.5 %, l4 31.9 %, l4_af16 27.5 %; `mip_close` 31.9 / 26.3 / 32.0 / 26.3 %.

**What you will notice.** Far leaves are denser and read as masses of leaf-sized squares instead of a speckle that shows the sky through; far ground
is smoother. The look is that of Minecraft 1.7+ with mipmaps. Close up nothing changes (the leaves in `mip_close` stay crisp).

**Frame rate** (RTX 4060 Ti, Vulkan, bench world 4242, view 10 chunks, render distance Far, medians of 5 interleaved rounds, `perf_ab`-style; the machine
was shared, so differences under about 5 % are noise; GL for scale):

| | spin avg fps | spin 1 % low | fly avg fps | fly 1 % low |
|---|---|---|---|---|
| GL | 652 | 184 | 600 | 157 |
| Vulkan `off` | 1011 | 250 | 820 | 218 |
| `l2` | 979 | 209 | 791 | 179 |
| `l2_af16` | 947 | 202 | 781 | 180 |
| `l4` | 1056 | 220 | 806 | 183 |
| `l4_af16` | 996 | 216 | 792 | 181 |

The average frame rate with levels is within the noise of `off` (a lookup that reads a smaller level is cheaper to fetch, the shader adds a few instructions);
the 1 % lows are 12 to 18 % lower in both phases (probably the atlas animation, which now also remakes the chain of each changed sprite: not measured
apart). Anisotropic 16x costs about 0 to 5 % more on average.

**Recommendation.** Keep both off by default (vanilla look). `mipmap_levels=4` with `anisotropic=16` is the cleanest picture for the far view and costs
little; `mipmap_levels=2` is the gentlest change. Not done: the items atlas (drawn through the GL emulator), `terrain_path=emulated`, and the mip levels of the
entity and GUI textures.
