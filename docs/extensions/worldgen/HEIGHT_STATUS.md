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

**WG-D4 (vertical loading, light, band notify) - done**
- `world/band_load.rs`: band tickets (players by horizontal distance and height, explicit `add_band_ticket`), the sweep (wake / sleep / evict), dormant
  entities, pending ticks and block entities kept in the band's blob (`BandMeta`), strays parked, `DeepFill` (the stub of the deep generator until WG-D8).
- `world/band_light.rs`: vanilla's light rules over the whole height (global heightmap for sky, removal + increase floods, load-time recompute and
  pull from the core band / neighbouring columns); `get_light` / `set_light` / `get_actual_light` / `check_light` / `find_light` fast path / `update_height_map`'s
  `& 0xFF` follow the bounds. Band writes (`set_block_band`, `set_block_metadata`) light and tell their neighbours (flag 1).
- Left: add / remove callbacks of band rows (WG-D3), the `server-relight` engine does not see the bands.

**WG-D5 (protocol v2, negotiation, vertical send window, client chunk store) - done**
- `MCRS|Proto2` (`mc-net/src/proto2.rs`): a Rust client lists it in its REGISTER, a server whose world has bands announces `[2][min_y][max_y]`, the client echoes it. Vanilla-bounds
  worlds and clients that never list the channel get the v1 packets only (the core band, not one extra byte). New ids 240..247: BandSections, BandUnload, BlockChangeV2,
  BlocksChangeV2, DigV2, PlaceV2, UseBedV2, EffectV2; the v1 packets and their codecs are untouched (allowlisted as the vanilla path).
- Server (`mc-server/src/proto2_net.rs`, `chunk_map.rs`): the vertical send window (`wanted`), band rows in the chunk map's own change list, v2 senders for block updates, world
  events and beds. Client (`net_client/chunks.rs`): band sections and band block changes in the chunk store (`set_band_block`, `apply_bands`), heights over the bands.
- World: band writes with flag 2 reach the chunk map (`changed_blocks`), block collisions read the bands (`block_collisions_list`).
- Not done: the build limit for DigV2 / PlaceV2 (WG-D3: `max-build-height` still refuses digs at y >= 256), renderers (WG-D6).

**WG-D7 (generator over the full range) - done**
- Overworld generator: raw chunk of column height H (128..512, `terrain.max_height` capped by the world top, `OverworldGenerator::set_top`); density grid of H/8 + 1 rows,
  per-chunk early-out above the rows that can still hold stone, tall surface builder (no Random draws above 127), carvers and snow on the column height, tree limits from the
  world top, blending over grids of different heights, tall chunk assembly (`Chunk::from_tall_blocks`, high band, heights, sky light). Vanilla columns (H = 128) take the old loops.
- Not converted on purpose: the Nether, End and superflat generators (vanilla only), the vanilla y ranges of ores / lakes / dungeons / springs in `populate.rs` and `feature.rs`
  (below 128; the core band keeps its draws, no extra Random draw), structures' y checks (WG-D3), `from_blocks` (the legacy 128-stride constructor tests use).

**Left in "storage / chunk format" and "world accessors"** (still the vanilla core band; vanilla-bounds worlds never reach them)
- `chunk.rs`: `populate_height_map` / `populate_heights_only` vanilla loops (kept as the zero-risk core path), `from_blocks` / `from_flat_layers`
  (legacy 128-stride constructors; the tall generator output goes through `from_tall_blocks`, D7), the `Sections` array itself (the core band, stays), the `Y` byte of a core section.
- `chunk_map.rs` (block-change / multi-block-change packets with y in a byte, section masks): WG-D5 (protocol v2). `worldgen_admin.rs` reports the bounds.
- `world.rs`: sky / block light (`get_light`, `set_light`, `get_actual_light`, `update_height_map`, light dirty marks): WG-D4. The add / remove callbacks,
  neighbour updates and `changed_blocks` log for a band row: WG-D3 (a band write skips them today, on purpose: the block-change packet cannot carry the y).
