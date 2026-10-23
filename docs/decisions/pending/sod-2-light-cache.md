## D-pending: SOD-2 light / AO input cache for the block renderer

**What.** `BlockRenderer` (`crates/client/src/block_renderer.rs`) gets an optional `LightCache`: for the cells in and 2 round the section being compiled (20^3),
the result of `BlockRenderer::light_color` (block light of the cell, the neighbour rule of `getBrightness`, `slab_shading_fix` path included: the cache sits
above both) and of `ao_light` (solid-block test, 0.2 / 1.0), each worked out on the first read and kept (`CacheEntry`: an `i32` and three flag bits, 8 bytes;
the 64 KB are allocated on the first read, so a section that draws nothing pays nothing). `sample()` (light and AO of a face corner) takes both from one
entry. `render_world::compile_chunk_in` turns it on (`enable_light_cache(ox, oy, oz)`); the other users of `BlockRenderer` (selection box, block entities,
falling blocks, hand) do not. A cell outside the window is computed as before. The 1.6.4 maths is untouched: the cache only skips recomputing a pure function
of an unchanging world, so the bytes cannot change; the escaped-read flag of a `MeshInput` copy sees the same cells.

**Concept followed (attribution).** Sodium's per-cell light / AO cache (a lazily filled array indexed by the cell, shared by a block's faces and its neighbours).
Reimplemented from the idea in our own code; no Sodium source copied.

**Not done.** "Per-face corner reuse" as a separate mechanism: the vanilla corner rules (`nw = west` when the diagonal blocks are not translucent) already reuse
samples, and the cache makes every other repeat (six faces, neighbouring blocks) a lookup. `liquid_light_color` (reads `world.light_color(.., 0)` directly) is
SOD-4's. Pooling the 64 KB array between compiles: not needed (draws-nothing sections still cost 22.3 -> 22.8 us, +2 %, noise level).

**Evidence (aws, release, `mesh_bench`, 7 rounds interleaved, two runs, VM idle).** Level slice without the cache (SOD-1 state) against with it:
`compile_all` -19.7 / -17.3 / -21.2 / -16.6 / -20.0 / -17.9 % on explore / forest / jungle / ocean / cave / superflat (second run within 0.1 point of the first);
per-section sums -21.0 / -17.4 / -21.5 / -16.4 / -19.3 / -17.3 %. Solid-only sections p50 579 -> 529 us (explore). Identity:
`mesh_bench::light_cache_meshes_are_identical` (all bench worlds, plain and after random edits; fancy / fast, AO 0 / 1 / 2, `slab_shading_fix` on / off, relight
overlay on / off via a `MeshInput`-style copy; cache over direct reads and over slice modes 2 and 1; escaped-read flag equal) byte-identical; unit test
`slab_shading_tests::the_light_cache_gives_what_the_direct_computation_gives` (40 random worlds of slabs, stairs, farmland, glass, leaves, water; 320 000 reads
in any order, inside and outside the window, fix on / off). The SOD-1 test keeps the cache off so it still proves the slice alone.

**Test-only switches.** `block_renderer::set_light_cache` (process-wide, like `level_slice::set_mode`) and the thread-local `SLAB_FIX_TEST` (the option is global
to the test process); the mesh tests serialize on `mesh_bench::MODES`. The shipped default is the cache on.
