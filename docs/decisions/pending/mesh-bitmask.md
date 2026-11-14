# MESH-BITMASK (builder, 2026-11-13)

- Per section, `LevelSlice::buried_rows` builds one u16 per (y, z) row: bit x = plain cube of render layer 0 whose six neighbours are all
  `solid_render` (leaves follow `fancy`; cells outside the slice read through the view, as `is_solid_render_at` does; only face neighbours are read,
  so the `escaped` flag of a MeshInput copy is unchanged). The mesher loop (`render_world.rs`, layer 0 only) calls `BlockRenderer::skip_buried`
  for such a cell: the same end state as the SOD-23 `buried_plain_cube` arm (full-box `prepare`, brightness 983055 for AO + non-emitter, no AO pending),
  without `render`, `update_shape` (a HashMap insert + metadata read) and the six reads. `begun`, `drew`, `tint_glass` unchanged.
- No registry row: lossless, same as SOD-1..4 / SOD-23 (static `BURIED_MASK_ON`, flipped by tests and the bench only; `MC_MESH_BENCH_MODES` 6th field).
- Decision: a plain cube's `updateShape` is assumed to be the full box (test `a_plain_cube_of_layer_0_is_the_full_box_for_every_metadata`).
- Not done: whole-section early return (the per-cell bit test already makes a buried section cheap: "none" kind 5.1 us -> 1.3 us); layer 1 plain
  cubes keep the old path (none exist in the tables). `tools/scripts/stress.py` does not exist on this base: no fill number.
- Bench (oracle VM, release, `MC_MESH_BENCH`, 7 rounds interleaved, vertex bytes equal): compile_all forest -33 %, jungle -30 %, ocean -30 %,
  swamp -31 %, river -30 %, cave -28 %, superflat -3 % (mostly air/surface), fluid/tint soups +-1 % (noise).
