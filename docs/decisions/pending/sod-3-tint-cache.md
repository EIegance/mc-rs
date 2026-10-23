## D-pending: SOD-3 biome tint cache for the block renderer

**What.** `BlockRenderer` (`crates/client/src/block_renderer.rs`) gets an optional `TintCache` for the section being compiled. 1.6.4 tints grass (id 2),
leaves other than spruce / birch (18) and water (8, 9) with the integer average of the 3 x 3 biomes round the block (`Block.getColorTint`, kept exactly: the
`r/9` per channel, the swamp water `0xE0FFAE`, the swamp grass / foliage mix of `Colormaps`). The cache holds, per kind (grass, foliage, water), the colour of the
biome of each column of the 18 x 18 window (the section's columns and one more on each side) and the average of each of the section's 16 x 16 columns. Both are
filled on the first read; `tint_average_cached` serves every later tinted block above in the same column from the average, and a neighbouring column's average
from the shared per-biome colours (nine reads become one). Storage (7 KB) is made on the first tinted block; a block outside the section is computed as before.
`render_world::compile_chunk_in` turns it on (`enable_tint_cache`). Tall grass (31), vines (106) read one biome, not an average: untouched.

**Concept followed (attribution).** Sodium's biome colour cache (colours per column of a slice, shared by the blocks that blend over them), reimplemented
from the idea in our own code; Sodium's blend radius and its other biome-colour changes are not taken (they change the picture).

**Why exact.** The cache only skips recomputing a pure function of the world's biomes, which do not change during a compile. A lazily filled cell reads
exactly the columns the direct computation would, so the escaped-read flag of a `MeshInput` copy is the same.

**Alternatives.** Caching the 16 x 16 averages only (no per-biome level): measured nothing extra to save, the per-biome level is where the nine-fold
saving is. Filling all 18 x 18 colours eagerly: a section with no tinted block would pay for it.

**Evidence (aws, release, `mesh_bench`, 7 rounds interleaved, two runs, VM shared at load 47-53).** Level slice + light cache, without the tint cache against
with it: `compile_all` explore -1.1 / -1.0, forest -0.5 / -0.6, jungle -0.8 / -0.8, ocean -0.8 / -0.9, swamp -0.4 / -0.8, river -0.6 / -0.7, tint_soup -1.5 / -1.5,
cave -1.0 / -1.1, superflat -1.7 / -1.7 %. Small (the 3 x 3 average was a minor part of a section's cost; the plan's 5-10 % estimate did not hold) but the
same sign in every world and both runs. Identity: `mesh_bench::tint_cache_meshes_are_identical` (every bench world incl. the new swamp, river, `tint_soup`
(grass, leaves, tall grass, vines, lily pads, water under a new biome every 3 blocks) and `fluid_soup`, plain and after random edits incl. biome edits; fast /
fancy, AO 0 / 1 / 2, over direct reads and slice modes 2 and 1, from the world and a `MeshInput`-style copy with the escaped flag equal) byte-identical;
unit test `slab_shading_tests::the_tint_cache_gives_what_the_direct_average_gives` (30 random 23-biome worlds with random colormaps, 120 000 reads).

**Test-only switches.** `block_renderer::set_tint_cache`; `ReadMode.tint` and the 4th field of `MC_MESH_BENCH_MODES` (`mode:margin:light:tint`).
