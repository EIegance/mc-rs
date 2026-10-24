## D-pending: anisotropic filtering is the terrain shader's, every tap kept inside its sprite

**What.** `anisotropic=2|4|8|16` (not vanilla; Vulkan native terrain with `mipmap_levels` > 0) no longer uses the sampler's hardware anisotropy.
`atlas_color` in `crates/render-vk/shaders/terrain.wgsl` takes N = min(ceil(Pmax / Pmin), max) equal taps along the footprint's long axis (the
GL_EXT_texture_filter_anisotropic recipe; Pmax / Pmin are the singular values of the pixel's uv Jacobian, not the longer / shorter of its two edge
vectors, which took a sliver for a square), each read at lod log2(Pmax / N) with the sampler's trilinear / nearest-magnification filter. Every tap
is kept in its own sprite (tile grid `misc.z`, the big sprites list): wrapped round into it when beyond it (the next block of the same sprite), then
clamped to the margin of half a texel of the level read. (Clamping only weighed the edge columns by the overshoot: softer than the hardware.) The sampler has `anisotropyEnable` off. The
most taps travel in `cam_frac.w` (`pass::UNIFORM_OFF_ANISOTROPY`), written by `set_mip_lanes` with the tile and level lanes. The mips-only path
(no anisotropy) takes the same code with one tap (explicit lod from the same gradient, so its margin is exact too).

**Why.** User report: with anisotropic filtering on, lines of the neighbouring sprite showed along block edges (water, planks), worse the higher the
level. Cause (proved, `a_floor_of_one_tile_shows_no_neighbour_at_any_anisotropy`, red tile A in a green atlas, grazing floor of one-block quads on an
RTX 4060 Ti): green up to 148/255 at 2x (0 at 1x trilinear, 7..14 from the hardware lod being a hair above the shader's). The tile clamp moved the
*centre* of the lookup by half a texel of the level; the hardware's taps run up to half the footprint's long axis (and, with the level capped at the
chain's end, far beyond the tile) from the centre, so they read the next sprite. Padding the atlas was not needed: a per-tap wrap + clamp never reads the neighbour, like padding
every sprite, but leaves the uv values (vanilla's) and the atlas layout alone, so AF off / mipmaps off is untouched, animated
sprites (water, lava; `atlas_mip_region`) need no extra upload, and big sprites (32 x 32 flow) keep working. After: 0 green at 0/2/4/8/16x in four
camera positions. Real scenes (`af_seams.txt`, `af_walls.txt`, `af_seam_shots.py`): before, the far plank / water walls show vertical bands and orange / dark
lines at block edges; after, clean and as sharp across the wall. Off (no mips) is byte-identical before / after in both scenes.

**Alternatives.** (1) A bigger centre margin: cannot cover a footprint longer than the tile (centre pinned, sharpness gone along the short axis). (2) Atlas
padding of 8..16 texels per sprite at every level: changes uvs / layout, stitcher, mip builder and the animation upload; rejected as above. (3) Hardware
AF with the sampler's border addressing: no per-sprite borders in an atlas.

**Cost / limits.** Up to 16 texture fetches per pixel where the footprint is elongated (one per pixel elsewhere); the hardware did the same work. Equal tap
weights (the hardware's are unspecified; look slightly different, sharpness kept: the floor test's finer-level pixels 1152 vs 0 without). The OpenGL
renderer has no mip levels / anisotropic filtering at all (the option is Vulkan-only, `gfx_rows`), so there is nothing to fix there.
The device's `maxSamplerAnisotropy` no longer caps the level (the text of the rows lost "The graphics card's limit caps it").
