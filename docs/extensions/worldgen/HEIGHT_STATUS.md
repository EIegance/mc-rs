Hand-written notes (`HEIGHT_STATUS.md`), copied here by the generator. A converted site disappears from the tables below, or is allowlisted
in `HEIGHT_ALLOW.txt` when it is the band layer itself; what is left in a category is for the slice named here.

**WG-D2 (bounds, bands, storage, accessors) - done**
- `WorldBounds` (`mc-worldgen-config/src/bounds.rs`, `worldgen/bounds.txt`, one-way `upgrade`); the server reads it when the world opens
  (`World::set_bounds`), a new world opts in with `worldgen-height=tall` (`HostConfig::worldgen_bounds`).
- `Chunk.ext` (`chunk_bands.rs`): deep band sections -8..-1, high band 16..31, sparse; pristine deep sections are not stored, empty high ones neither.
  `Chunk::get_block / get_metadata / section_at / section_at_mut / set_block` take any y; the core band is the old array path behind one compare.
- Format v2 (`chunk.rs`, `FORMAT_VERSION`): `MCRS.Format`, `MCRS.Bands`, `MCRS.Heights` (u16 minus `MinY`), zlib blobs `MCRS.Deep` / `MCRS.High`
  that stay unparsed until `Chunk::ensure_band`. A chunk whose bands hold nothing is written exactly as v1. Format 3 and up is refused.
- Heights: `populate_height_map` / `populate_heights_only` and the band write path (`update_column_height_after_write`) run over the bands.
- World accessors converted: `get_block`, `get_block_metadata`, `set_block_with_metadata`, `set_block_metadata` (band rows: block, metadata, counters,
  height, block entities only), `is_area_loaded_box`, `get_block_entity` / `lookup_block_entity`, `adopt_bounds` on every chunk that enters the world.

**Left in "storage / chunk format" and "world accessors"** (still the vanilla core band; vanilla-bounds worlds never reach them)
- `chunk.rs`: `populate_height_map` / `populate_heights_only` vanilla loops (kept as the zero-risk core path), `from_blocks` / `from_flat_layers`
  (generators: D7), the `Sections` array itself (the core band, stays), the `Y` byte of a core section.
- `chunk_map.rs` (block-change / multi-block-change packets with y in a byte, section masks): WG-D5 (protocol v2). `worldgen_admin.rs` reports the bounds.
- `world.rs`: sky / block light (`get_light`, `set_light`, `get_actual_light`, `update_height_map`, light dirty marks): WG-D4. The add / remove callbacks,
  neighbour updates and `changed_blocks` log for a band row: WG-D3 (a band write skips them today, on purpose: the block-change packet cannot carry the y).
