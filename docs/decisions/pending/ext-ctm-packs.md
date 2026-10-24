## D-pending: EXT-CTM packs - connected textures from resource-pack `.properties` files (client extension, default off)

**What.** `connected_textures=off|pack|glass|glass+panes` (new level `pack`, between off and glass). With the option not off, the CTM rules of the selected /
launcher resource packs (`assets/minecraft/optifine/ctm/**.properties`, `.../mcpatcher/ctm/**.properties`: the OptiFine / MCPatcher format as the Continuity
specification extends it) decide the sprite of a block face; where no rule gives a tile the built-in glass / panes / bars look of the level applies (`pack`:
none). Off is unchanged: `Atlas::pack_ctm` is `None`, the mesher's extra test is one `Option` check, the atlas and the meshes are the original's.

**Methods.** `ctm` (47), `ctm_compact` (5, baked into the 47 when the pack loads), `horizontal`, `vertical`, `horizontal+vertical`, `vertical+horizontal`,
`top`, `random` (weights, symmetry, randomLoops, linked), `repeat` (width, height, symmetry), `fixed`. Not supported (the file is dropped with a message on
stderr): `overlay*`, `ctm.N` overrides of compact, `matchTiles` paths with a namespace. Filters: `matchBlocks` (ids, names, `id:meta,meta`), `matchTiles`
(the face's base sprite), `metadata`, `faces`, `connect=block|tile|material|state`, `innerSeams`, `heights`/`minHeight`/`maxHeight`, `biomes`, `weight`.
Order: by `weight` (high first), then path; rules for the sprite (`matchTiles`) before rules for the block; the first that gives a tile wins (a `top` rule with
nothing above gives none and the next is tried). A file with no match property takes it from its name (`block<id>`, `block_<name>`, else a tile name).

**How.** `ctm_pack.rs` (parse, tables, matching, no game), `ctm_pack_load.rs` (reads the packs' files and the tile images; tiles become atlas sprites
`ctm:<path>`, compact tiles `ctm:<file>#<n>`), `Resources::list`, `Atlas::stitch_dir` (stitches them when the level is not off), `block_renderer/connected.rs`
(`pack_tile`, hooked in `sprite_world` and in the pane quads). The tables are the specification's (`CTM_INDEX`: 256 neighbour combinations -> 47 tiles; the
horizontal / vertical maps; the two secondary maps of the combined methods; compact quadrants). A test pins the texture directions of the 6 faces to the
vertices the mesher really emits.

**Assumptions (no OptiFine here to ask; flagged).** (1) `connect=block` = same id AND same metadata (1.6.4 metadata is the colour / variant; OptiFine's old
code compared it, later versions compare the block state). (2) `random` uses our own position hash, not OptiFine's (the spec does not give it): the weights
and symmetry hold, the exact picture per cell differs from OptiFine's. (3) The texture's left / up on a face is the unrotated one of the vanilla face
tesselators; blocks that rotate their UVs (logs, pistons) are not rotated. (4) Block names: the original's registry keys (so `stonebrick` is cobblestone, as in
1.6.4), then later names for the common blocks (`cobblestone`, `planks`, `glass_pane`, `iron_bars`, `stone_bricks`, `wool`, ...); numbers always work.

**Alternatives.** Per-quad splitting of compact tiles (as Continuity does) vs baking 47 tiles at load: baking, same picture, no mesh change. Overlay methods: need
a second quad layer over a face (z-fighting, pass order); left for later.

**Evidence.** Unit tests `ctm_pack::tests` (tables, parsing, order, compact), `ctm_pack_load::tests` (the pack of `testdata/ctm_pack`, written by
`tools/scripts/gen_ctm_testpack.py`; folder and zip), `connected::pack_tests` (each method through the mesher, panes, forced sprite, face axes).
