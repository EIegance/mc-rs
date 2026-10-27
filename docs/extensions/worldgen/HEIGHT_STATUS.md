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

**WG-D5 (protocol v2, negotiation, vertical send window, client chunk store) - done**
- `MCRS|Proto2` (`mc-net/src/proto2.rs`): a Rust client lists it in its REGISTER, a server whose world has bands announces `[2][min_y][max_y]`, the client echoes it. Vanilla-bounds
  worlds and clients that never list the channel get the v1 packets only (the core band, not one extra byte). New ids 240..247: BandSections, BandUnload, BlockChangeV2,
  BlocksChangeV2, DigV2, PlaceV2, UseBedV2, EffectV2; the v1 packets and their codecs are untouched (allowlisted as the vanilla path).
- Server (`mc-server/src/proto2_net.rs`, `chunk_map.rs`): the vertical send window (`wanted`), band rows in the chunk map's own change list, v2 senders for block updates, world
  events and beds. Client (`net_client/chunks.rs`): band sections and band block changes in the chunk store (`set_band_block`, `apply_bands`), heights over the bands.
- World: band writes with flag 2 reach the chunk map (`changed_blocks`), block collisions read the bands (`block_collisions_list`).
- Not done: light of band rows (WG-D4), renderers (WG-D6). (The build limit for DigV2 / PlaceV2 is WG-D3's, done.)

**WG-D7 (generator over the full range) - done**
- Overworld generator: raw chunk of column height H (128..512, `terrain.max_height` capped by the world top, `OverworldGenerator::set_top`); density grid of H/8 + 1 rows,
  per-chunk early-out above the rows that can still hold stone, tall surface builder (no Random draws above 127), carvers and snow on the column height, tree limits from the
  world top, blending over grids of different heights, tall chunk assembly (`Chunk::from_tall_blocks`, high band, heights, sky light). Vanilla columns (H = 128) take the old loops.
- Not converted on purpose: the Nether, End and superflat generators (vanilla only), the vanilla y ranges of ores / lakes / dungeons / springs in `populate.rs` and `feature.rs`
  (below 128; the core band keeps its draws, no extra Random draw), structures' y checks (WG-D3), `from_blocks` (the legacy 128-stride constructor tests use).

**WG-D3 (server game logic over the world's bounds) - done**
- `World::min_y / max_y / void_y` (vanilla 0 / 256 / -64). Every game-logic literal now reads the bounds: the void kill (`min_y - 64`) of players, mobs, items, boats, carts, bobbers, pearls,
  fireworks; falling blocks and dragon eggs (floor `min_y`, removal outside `min_y + 1..=max_y`); pistons and redstone (`piston_push` / `piston_can_extend` / moving blocks); doors, vines,
  mushrooms, signs, fireballs, endermen, portals (search from `max_y` down to `min_y`), beacons, bats; the pathfinder (nodes keyed by the exact cell in an extended world, memo rows from the bounds).
- Band rows are real blocks now: `set_block_band` runs the removed / added callbacks (`run_removed_callbacks` / `run_added_callbacks`, shared with the core row), block entities, scheduled
  ticks (sand, water, lava), neighbour updates and the dirty log; `set_block_metadata` of a band row likewise. Random ticks reach loaded band sections (`tick_band_sections`).
- Weather: `get_precipitation_height` walks from the highest band section to `min_y`; band writes drop the cached height; `can_freeze` / `can_snow_fall` read the block light of band rows.
- Spawning: the vanilla attempt per chunk is unchanged; an extended world adds one attempt per chunk for the deep band (its loaded non-empty sections) and the high band (up to its highest
  non-empty section); the sky-light and underground rules read the band sections' stored light (`light_at`, `sky_light_at`). Mob caps are untouched.
- Server: `Net::build_limit` (the world's top in an extended world, `max-build-height` otherwise), `/setworldspawn` and `/spawnpoint` take `min_y..=max_y`, `/spreadplayers` scans the bounds.
- Kept on purpose (allowlisted): entity section lists clamp to the core band (queries clamp the same way: correct, only slower at the edges), `PathNode.hash` for vanilla bounds, the cave
  ambience rows 0..127, the Nether's dimension height 128, the `worldHeight: 256` field of the vanilla Respawn packet, the `max-build-height` property itself.
- Not done: light of band rows (WG-D4), structures' y rules (generation: they stay in the core band), the client's own void / limits (WG-D6).

**WG-D6 (the client over the world's bounds) - done**
- One section range for the whole client: `Game::sync_span` follows the world's bounds (`min_section .. max_section`, vanilla 0..16) into `WorldRenderer::set_section_range` (slot grid
  `(z * rows + y) * count_x + x`, rows counted from the lowest section), `MeshQueue::set_span` (masks and flags per column up to `MAX_SY` = 40), `RegionCuller::with_span`, the section graph's
  jobs (`Job::rows`) and the sink (`TerrainSink::set_section_range`: the Vulkan terrain's region boxes and its culling tree cells span the world's rows, `book::world_y`).
- Meshing reads the bands: `ChunkMapView` (light clamps, `y_span`, `section_at`), `LevelSlice`, `compile_chunk*`, the perf layer's `mesh_ahead` copies (band sections in the snapshot), the
  occlusion test. A missing section below the core band is dark. The client relight (`client_light`) covers the core band only: a chunk with bands is drawn with the server's light.
- Light on the client: a band block change runs `World::check_light` (the band engine) as a core change does; the deep band counts as made once its sections arrive.
- Sky / fog: the void darkening of the clear colour and of the render-distance fog counts from the world's bottom (`min_y`); the horizon (63) and the clouds (128, option `cloud_height`) are unchanged.
- Weather: the client's precipitation height walks down from the top of the high band to `min_y`. F3 names the band. Particles need no change (they take the world's accessors).
- Not done on purpose: the integrated (single-player) server still opens vanilla-bounds worlds (`worldgen: None` in `integrated.rs`); the client relight overlay for chunks with bands.

**Left in "storage / chunk format" and "world accessors"** (still the vanilla core band; vanilla-bounds worlds never reach them)
- `chunk.rs`: `populate_height_map` / `populate_heights_only` vanilla loops (kept as the zero-risk core path), `from_blocks` / `from_flat_layers`
  (legacy 128-stride constructors; the tall generator output goes through `from_tall_blocks`, D7), the `Sections` array itself (the core band, stays), the `Y` byte of a core section.
- `chunk_map.rs` (block-change / multi-block-change packets with y in a byte, section masks): WG-D5 (protocol v2). `worldgen_admin.rs` reports the bounds.
- `world.rs`: sky / block light (`get_light`, `set_light`, `get_actual_light`, `update_height_map`, light dirty marks): WG-D4. The add / remove callbacks,
  neighbour updates and `changed_blocks` log for a band row: WG-D3, done.
