## D-pending: F5 mipmapped terrain atlas and anisotropic filtering (Vulkan, not vanilla)

**What.** Keys `mipmap_levels` (0 = off = vanilla, 1..4) and `anisotropic` (off / 2 / 4 / 8 / 16, ignored while levels are 0), both default off; launcher fields
(Details group), two rows on the in-game Rust Graphics "Details" page (restart needed, Vulkan only). Both off: Vulkan frames are byte-identical to main's.
Pieces: `client/src/atlas_mip.rs` builds the chain per tile (alpha-weighted 2 x 2 box filter, colour filled under transparent texels, alpha scaled per level so
the share of the level's area that passes `GL_GREATER 0.1`, read bilinearly, equals the full-size tile's: `field_coverage` / `coverage_scale`);
`TerrainSink` got `mip_levels` / `atlas_mipped` / `atlas_mip_region` (the GL sink ignores them); an animated sprite re-sends its base and every level;
`render-vk` `Terrain::with_filter(TerrainFilter)` makes the atlas image with the levels, an immutable sampler (nearest mag, linear min and between levels, AF
capped by the device limit, `samplerAnisotropy` now enabled) and the staged per-level uploads; `terrain.wgsl` samples with `textureSampleGrad` and moves a
minified lookup into its tile by half a texel of the level in use (the tile grid is `misc.z`, the two 32 x 32 flowing liquids are listed in 8 uniform
entries), so a bilinear footprint never reads the neighbouring sprite. `misc.w` = 0 keeps the old `textureSampleLevel(.., 0)` path.

**Why / alternatives.** AF needs levels; vanilla has none. Rejected: (1) a padded second atlas with remapped vertex UVs (changes the compact vertices and the
workers' converter, atlas size); (2) padding in the stitched layout (changes GL's layout); (3) a plain GPU `vkCmdBlitImage` chain (neighbours bleed into
every level, cut-outs close up); (4) coverage by counting passing texels (first version: far leaves came out solid, because linear filtering makes the passing
area larger than the passing texels); (5) 1.7's nearest-between-texels (brief asked for linear). Chosen look: Minecraft 1.7-like, a crossroads (`vk-mipmaps`,
`docs/reports/vk-choices/f5-mipmaps.md`), default off.

**Known limits.** Items atlas (GL emulator), `terrain_path=emulated`, entity / GUI textures: no levels. An anisotropic footprint can still leave a tile along
its long axis at grazing angles (the clamp moves the centre, not the extra probes). A level of 1 x 1 or 2 x 2 texels can only be all or nothing, so the
coverage of far foliage is kept to within about 15 % (never less than the sprite has). Mesa lavapipe (the VMs) reports AF but filters isotropically: the
picture check `anisotropic_filtering_reads_a_finer_level...` skips there and was run on the RTX 4060 Ti (`MC_TEST_REAL_GPU=1`).

**Evidence.** GL: `gltrace.py diff` base (`gl-trace`) vs this branch (`gl-trace,vulkan`), 40 default scenes: `GLTRACE OK 40/40`; `screens.py all` GL with
defaults, 13 scenes 0.000 %. Vulkan defaults: 12 terrain scenes (plains forest rain sunset water ice leaves_big plains_fast view_water fog_landscape occl_open
anim_blocks7) byte-identical (`filecmp`) between main's Vulkan exe and this branch's; validation 0 errors / 0 warnings in all 10 Vulkan pictures of the crossroads
and in the 11 `terrain_mip` tests (RTX 4060 Ti, layer 1.4.357 via `VK_LAYER_PATH`, and lavapipe). Tests: `atlas_mip` (13: sizes, padding / no bleed, alpha
weighting, coverage on a synthetic and the vanilla atlas, thin tile never vanishes), `mip_options`, `gfx_options` / `gfx_rows` / launcher key tests, `render_world`
sink tests, `render-vk` `terrain_mip` (levels, nearest magnification, tile clamp with and without, big sprites, animation updates, fewer levels, AF), sampler
unit tests. GCP: mc-server, mc-core, client (vulkan), render-vk, launcher 2207 passed, 0 failed (before the last test-only commit; client / render-vk /
launcher rerun after it, with the feature: 1374 passed, 0 failed). Clippy: `remote.py clippy --vm gcp` CLIPPY OK; `cargo clippy -p render-vk -p client -p launcher --features client/vulkan
--all-targets` only main's `screen.rs` large-enum warning. FPS (5 interleaved rounds, spin / fly, GL 652 / 600, off 1011 / 820, l4 1056 / 806, l4_af16 996 / 792).
Mutants (`tests/mutants/f5.py`, 43 hand-picked, Oracle VM): 32 killed, 11 survived; tests added for 8 (`f5b.py`: 8 killed). Survivors explained: `coverage < 1.0`
(a solid tile gets s = 1 from the search anyway, only slower); `.min(255.0)` in `field_coverage` (the growth it stops is below the 4 x 4 samples per texel);
`full_mips[..]` fold of a region into a level still waiting for its upload vs queueing the region (same pixels: regions are copied after the whole levels).
