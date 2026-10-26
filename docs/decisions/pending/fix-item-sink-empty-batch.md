## D-pending: item_sink accepts empty batches and falls back instead of panicking

What: `item_sink::eligible` treats a batch with no vertex as part of a mesh (it holds nothing); `mesh_bytes` / `extruded_mesh` return None for a real
non-conforming batch (logged once per sprite) and `draw_extruded` then draws the tesselator batches, as the GL renderer does. No more panic.

Why: v0.6.10 crashed on joining a server (`item_sink.rs:78`, "an item mesh is made of quads with texture coordinates and normals only"). Item Model
Fix (`FixedItem::batches`) always emits six batches; for a blank sprite (every texel alpha <= 0.1, e.g. a resource-pack item) the four side batches
are empty, and a `Tesselator::begin` batch without a vertex has `textured = false`, so the native item path asserted. Vanilla's slab always has 66 quads.

Alternatives: skip empty batches in `FixedItem::batches` (would change the batch count that `the_batches_keep_vanillas_order...` pins); always panic
(rejected: a bad mesh must never crash the game).

Evidence: tests `item_sink::tests::empty_batches_are_part_of_a_mesh_and_a_bad_batch_is_a_fallback_not_a_panic`,
`item_model_fix::tests::every_slab_conforms_to_the_item_sinks_mesh_contract` (blank, one-texel, full, random masks; item and glint modes; vanilla slabs),
and the real-sprite test now also feeds every vanilla item sprite's slab into `mesh_bytes`.
