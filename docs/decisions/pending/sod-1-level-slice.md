## D-pending: SOD-0 mesh_bench and SOD-1 level slice for the mesher

**What.** (1) `crates/client/src/mesh_bench.rs` (test module, `MC_MESH_BENCH=1`): `compile_all` and per-section ns over fixed worlds (explore, forest,
jungle, ocean, cave, superflat), median of 7, modes interleaved. (2) `crates/client/src/level_slice.rs`: `ChunkMapView` gets an optional `LevelSlice`, built
once per `compile_chunk_in`: flat cells (block id, metadata, and the three light answers the view would give: `light(sky)`, `light(block)`, the base case of
`raw_brightness_with`) of the section plus 1 cell on every side, and the biome ids of that footprint. `get_block`, `get_metadata`, `light`, the raw brightness
and `biome` answer from it inside the slice and by the old chunk path outside (the `ViewBound` escape flags are unchanged: the slice lies within the window
columns and the sections `sy-1..=sy+1`, which a `MeshInput` copy holds). Not vanilla's structure, the mesh is vanilla's byte for byte.

**Why a test, not an example.** The client is a bin crate without a lib; an `examples/` file cannot reach `render_world`.

**Exactness guards.** No slice (the old path) when: the mode is 0, the view has no 3 x 3 window, a section of the window has non-standard array lengths or no
sky light while the view is sky-lit (the old path then panics where it always did), the section has no block (nothing to draw; a slice costs more than the
scan). With the client relight's overlay on, the slice holds ids, metadata and biomes only; light reads use the overlay as before.

**Evidence (aws, release, interleaved, 7 rounds).** Per-section time -15.6 / -14.9 / -15.4 / -15.1 / -15.2 % on explore / forest / jungle / ocean / cave,
-6.3 % superflat; `compile_all` -15.0 / -14.3 / -14.4 / -14.7 / -15.3 / -5.9 %. Margin 1 beat 2 and 3; ids-only (no light) gave -11.5 %. Identity:
`level_slice_meshes_are_identical`, 15 055 sections (plain and randomly edited) x 5 modes and margins, from the map and from a `MeshInput`-style copy
(escaped-read flag equal too): byte-identical. Numbers in docs/research/SODIUM_PLAN.md 5.1.

**Alternatives.** A slice of 3 x 3 x 3 whole sections (the plan's wording): 110 k cells to fill per compile, far more than the reads need (measured:
margin 3 already loses to 1). Lazy per-cell fill: a branch per read. A clone cache shared by neighbouring `MeshInput`s: left to SOD-12.

**Open.** Global `level_slice::set_mode` / `set_margin` exist for the bench and the test; the default (mode 2, margin 1) is the only one the game uses.
The screens and `gltrace` gates run in the land.
