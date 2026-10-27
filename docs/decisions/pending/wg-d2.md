# WG-D2: world bounds, bands, format v2 (decisions the spec left open)

- **Bounds file**: `<world>/worldgen/bounds.txt` (`min_y=` / `max_y=`, `max_y` exclusive, multiples of 16, must contain 0..256, `min_y >= -128`,
  `max_y <= 512`). It lives in the worldgen folder, so only worlds with the `worldgen` extension can be tall. No file = vanilla 0..256.
- **Opt-in at creation**: dedicated key `worldgen-height` (`vanilla` default, `tall` = -128..512), World Gen page, NextWorld. Not offered in the
  integrated client's Create World yet (client UI is WG-D6); `HostConfig::worldgen_bounds` is what both would set.
- **One-way upgrade**: `WorldBounds::upgrade(world_dir, new)` widens only. Backup = `level.dat` copied to `level.dat.before-bounds`, NOT the
  region files: chunks are never rewritten by the upgrade (a v1 chunk loads unchanged and becomes v2 only when a band is touched), so the
  vanilla-shaped data stays valid. No UI/command calls `upgrade` yet.
- **Chunk format v2** (`chunk.rs` docs): vanilla-shaped data stays; adds `MCRS.Format=2`, `MCRS.Bands`, `MCRS.Heights` (u16 minus MinY),
  `MCRS.Deep` / `MCRS.High` (zlib NBT blobs, parsed only by `Chunk::ensure_band`). Written only when a band has content; otherwise the record is
  byte-identical to v1. Block entities above/below the core band go into their band's blob. Format >= 3 is refused (`ChunkError::NewerFormat`).
- **Pristine deep sections**: a generated deep section (`ExtBands::insert_generated`, for WG-D8) is not stored until something touches it; a touched
  deep section is stored even when empty again (else it would regenerate as stone). High sections: stored when non-empty. Until D8 exists the deep
  band reads as air where nothing was written.
- **Heightmaps**: in memory they stay `Vec<i32>` (already wider than u16; a conversion would touch ~200 sites for nothing). The u16 is the storage
  form (`MCRS.Heights`, offset by MinY, so negative heights work). The vanilla `HeightMap` int array of a v2 record is clamped to 0..=256.
  An empty column has height 0 (as vanilla), also after removing the last band block.
- **Band writes are raw** (`World::set_block_band`): block, metadata, section counters, column height, block-entity map. Deliberately NOT done:
  lighting (WG-D4), add/remove callbacks and neighbour updates (WG-D3), `changed_blocks` / dirty logs and block-change packets (WG-D5: today's carry y
  in a byte). New high sections start with full sky light, deep ones with none.
- **Corrupt band blob**: kept as stored, the band reads as air and refuses writes, the chunk still saves the same bytes.
- Perf: `worldgen_bench` radius 6, 2 seeds, interleaved A/B: identical chunk hashes; full pipeline 1.481 / 1.456 ms (base) vs 1.479 / 1.496 ms (new)
  per populated chunk, height map + sky stage 0.127 vs 0.126 ms: noise.
