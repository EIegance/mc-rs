## D-pending: SOD-23 byte-identical speed-ups of the block mesher

No setting (pure speed-up, always on, output unchanged). Proof: `mesh_bench::hash::mesh_hash` (all bench worlds, fancy and fast) gives the same total
`6b01863510fb4a0d` before and after, every per-world hash equal; the SOD-1..4/12 identity tests and the new differential test pass.

**What (all in `crates/client/src`).**
1. `render_world::compile_view`: a section whose blocks are all air returns None before the renderer / slice are built (same result as the 4096-read scan);
   the scan reads the section's own rows from the slice (`LevelSlice::block_row`), a row of air skipped.
2. `Atlas::table_sprite`: the sprite of a block render table entry (`BlockRender::sprite_index`) is looked up by name once per atlas, then read from an
   atomic memo (was an FNV hash + string compare per face). `grass_overlay` is looked up once per renderer.
3. `solid_render_table` (one byte per id) instead of `info(id)` chains in `is_solid_render_id`; `LevelSlice` keeps block ids in their own `u16` array.
4. `buried_plain_cube`: a full opaque standard cube (table-derived, minus the ids `should_render_face` has its own arm for, leaves, observer) with six opaque
   full-cube neighbours skips `tesselate_block`; the state it would have left (`ambient_occlusion = false`, the AO path's `tess.brightness(983055)`) is set
   by hand. `block_renderer/buried_tests.rs` compares the full state and a trailing vertex against `update_shape` + `tesselate_block` for every table id x
   metadata x neighbour kind x fancy/AO.

**Numbers** (Oracle VM, `perf_event_open` user instructions of one single-thread pass over the bench worlds' sections, `mesh_bench::mesh_instr`,
`MC_MESH_INSTR=1`; M instructions before -> after, ms in brackets; the ms are one run on an idle machine):
explore 13790 -> 7496 (-46 %, 821 -> 448 ms), forest 9994 -> 5135 (-49 %), jungle 10519 -> 5602 (-47 %), ocean 10167 -> 5524 (-46 %), swamp 9779 -> 5246 (-46 %),
river 9987 -> 5337 (-47 %), cave 13380 -> 7133 (-47 %), superflat 2813 -> 992 (-65 %), tint_soup 2297 -> 2111 (-8 %), fluid_soup 2241 -> 2063 (-8 %; the
soups are dense random blocks: nothing is buried).

**Decision.** `OWN_RULE` in `plain_cube_table` lists the ids of `should_render_face`'s own match arms by hand; a new arm for a solid cube must join it (the
differential test only covers the ids the table lets through, so it would not notice). Chosen over deriving it because the rule is a plain `match`.
