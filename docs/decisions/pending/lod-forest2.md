# lod-forest2: forest tuning (branch lod-forest2)

Decisions (the spec did not settle them):
1. **Truth = vanilla's own population.** `crates/mc-core/tests/forest_truth.rs` loads real chunks (`World::load_chunk`, seed 4242) in 5 x 5 areas of one biome and
   measures the canopy from above (cover, mean height over the ground, tall share, leaf and log blocks) against the list on the same chunks. The tuning
   numbers below come from it (`FOREST_TRUTH=1` prints the table by failing the test).
2. **Trees reach over chunk edges.** The old margin (trunk >= canopy radius from the edge) left the edge columns bare (cover 0.69 against 0.89 in jungle). A
   chunk now takes the trees of its 8 neighbours that reach into it (`forest::trees_near`); a tree whose trunk is in a neighbour stands on the nearest column
   of this chunk. Levels 2-3 do the same with one ring of chunks round the node.
3. **Clear-space rules as statistics**: a jungle tree / huge tree / big oak is refused near an earlier vine-bearing tree (vines are not air for the generators'
   clear check), conifers refuse a trunk within 3, and 1 in 4 conifers / 1 in 3 huge trees stand on a slope that stops them. All hashed from the list, the
   same at every level.
4. **New shapes**: `Huge` (2 x 2 trunk, parasol of 3 discs radius 5/4/3, branch discs), `Ball` (big oak, radius 4). Jungle tree height 4 + rand(7) + rand(3).
5. **Levels 4+**: a voxel column holds a canopy with the chance of the biome's cover (stats), as tall as a draw from the list's canopy-top quantiles; the leaf
   voxels are whole (fill code 0, an opaque canopy). When the canopy lies inside the ground voxel, that voxel's top is the leaf voxel (`Canopy::ground`).
   `SAMPLER_VERSION` 3 -> 4.
6. **Snow on far canopies**: leaf tops of voxels >= 2 blocks in cold biomes (temperature <= 0.15, tint table slot 7 = "SNO") are whitened in the shader;
   near (block > ~12 px) a frost of 40 % keeping the leaf texture, far the full 85 %, blended on blocks per pixel (user: full snow blocks are obvious
   near and zoomed).

Not done: terrain-aware clear checks (slopes are statistical), vines, snow on level-1 canopies of real chunks beyond the shader's tint.
