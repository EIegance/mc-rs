## D-pending: SOD-4 fluid corner-height cache and fluid light on the SOD-2 footing

**What.** `BlockRenderer` gets an optional `FluidCache` for the section being compiled (`render_world::compile_chunk_in` turns it on, `enable_fluid_cache`).
It keeps two things `tesselateLiquid` asks for again and again:
- `liquid_height` (`getLiquidHeight`, 1.6.4's maths untouched, `liquid_height_direct`): per (corner, fluid material) for the corners of the section's blocks,
  17 x 16 x 17, water and lava apart (a corner is asked for by the four blocks that meet there; the material tests, metadata reads and loss table run once).
- `liquid_light_color` (`LiquidBlock.getLightColor`: the larger sky and block light of the cell and the one above): the cell's raw `world.light_color(x, y, z, 0)`
  per cell of the section widened by one cell (18^3), each cell read for itself and as the cell above another. This is the light the SOD-2 `LightCache`
  could not serve: that one keeps the light *with* the block's emission and the neighbour rule, this one the raw value; both now sit behind the same
  "first read computes, later reads look up" footing and the same window idea (SOD-2's open note on `liquid_light_color`).
Both are filled on the first read and allocated on the first fluid block (a section with no fluid pays nothing); outside the window, or for a material other
than water / lava, the direct computation runs. NaN corner heights (all four neighbours solid) are stored by value with a separate `set` flag.

**Concept followed (attribution).** Sodium's fluid renderer caches corner heights per column and shares them between the four blocks that meet at a corner;
reimplemented from the idea. Its smooth fluid light and its height changes are not taken (1.6.4's flat fluid light and corner heights stay).

**Why exact.** Pure functions of the unchanging world; lazy fill reads exactly the cells the direct run reads, so the escaped-read flag of a `MeshInput` copy
is the same.

**Evidence (aws, release, `mesh_bench`, 7 rounds interleaved, two runs, VM shared at load 15-50).** Tint cache on, without the fluid cache against with it, per-section
sum: explore -0.0 / -0.4, forest +0.1 / +0.0, jungle -0.3 / -0.4, ocean -0.6 / -0.5, swamp -0.7 / -0.5, river -0.6 / -0.6, cave -0.3 / -0.3, superflat +0.3 / +0.2 %;
the synthetic `fluid_soup` (75 sections of water and lava of every metadata, falls) -8.2 / -8.1 % (`compile_all` -3.0 / -3.6 %); fluid sections of the ocean p50
598.8 -> 594.3 us, swamp 632 -> 613 us. So real worlds gain well under 1 % (a fluid section's time is mostly the surface quads and the light, not the corner
heights), fluid-dense sections 2 to 8 %. Kept: the sign is the same in every fluid world and run, and the cost to a section with no fluid is nil. Identity:
`mesh_bench::fluid_cache_meshes_are_identical` (23 705 sections of every bench world incl. ocean, river, swamp, `fluid_soup`, plain and after random edits; fast / fancy,
AO 0 / 1 / 2; direct reads and slice modes 2 and 1; from the world and a `MeshInput` copy with the relight overlay on and off; escaped flag equal; 5494 with a
translucent layer) byte-identical; unit test `slab_shading_tests::the_fluid_cache_gives_what_the_direct_computation_gives` (40 random worlds of water / lava /
rock with every metadata, 160 000 reads of heights and light in and outside the windows, any order).

**Test-only switches.** `block_renderer::set_fluid_cache`; `ReadMode.fluid` and the 5th field of `MC_MESH_BENCH_MODES` (`mode:margin:light:tint:fluid`).
New bench worlds (SOD-3 / SOD-4 gates): `swamp`, `river`, `tint_soup`, `fluid_soup` (`mesh_bench::soup_world`).
