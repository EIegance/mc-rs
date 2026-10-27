# WG-D4: vertical loading, dormant content, band light (decisions the spec left open)

- **Two levels, not one.** *Parsed* (a band's blob is read, its pristine deep sections made, its light computed) happens by itself on the first block read or write
  in the band (`World::band_ready`; the D2 behaviour, so every accessor stays correct). *Awake* (its entities, ticks, block entities are in the world) needs a
  ticket. This keeps a core update at y 255 from waking a mob farm at y 300. A parsed, unwanted band goes back to its blob after `grace` ticks.
- **Tickets**: a player within `deep_distance` (6) chunks while below y 32 (2 sections), or within `high_distance` (8) chunks while at or above y 192 (4 sections
  under 256); explicit `World::add_band_ticket(cx, cz, band, ticks)` for the sources the plan names (falling block, redstone, piston: D3 calls it). The plan
  said "view distance" for the high band; the world does not know it, so 8 is a config value (`BandLoadConfig`). Not in the settings registry yet: no key,
  no UI (defaults only). Add `worldgen-band-*` rows when the user wants to tune them.
- **Sweep**: every 10 ticks (`tick_server`, only when the bounds are not vanilla), wakes at most 24 bands per sweep nearest first, sleeps an awake band 100 ticks
  after it was last wanted, evicts a parsed band 100 ticks after it was last used. A tall world where nobody leaves y 32..192 has an empty watch list: the sweep is
  22 ns. Measured `tick_server` (19 x 19 chunks, one player at y 64, 5 interleaved rounds of 300 ticks): vanilla bounds 0.5326 ms, tall bounds 0.5341 ms (+0.3 %).
- **Dormant**: entities (saved NBT), pending ticks (`delay` frozen, as an unloaded chunk's) and block entities live in the band's blob (`Entities`, `Ticks`,
  `TileEntities`), never in the vanilla-shaped lists of an extended chunk. A tick scheduled for a band that is not awake, and a block entity created there, are
  kept dormant at once. An entity found in a band that is not awake (it fell or walked in) is parked at once. A band with a player, a rider or a vehicle in it does
  not sleep. A moving piston in a sleeping band keeps ticking until it lands (not worth the plumbing).
- **Old lists**: entities / ticks of a band found in a chunk's main lists (a save from before this slice, or the in-memory unload without a world directory) are diverted to the
  band's dormant lists when the chunk loads.
- **Deep stub**: `DeepFill::{Air (default), Stone}` (`World::set_deep_fill`); stone in every cell of the bounds, no bedrock floor. WG-D8 replaces it.
- **Light**: vanilla's rules over the whole height. Sky = the global heightmap (so an island at y 300 shades the core band with the high band out of memory); a band
  that is not in memory reads as its approximation (open sky 15, shaded 0, block 0). Band load recomputes the band's light and pulls from the core band and neighbouring
  columns; core changes within 15 of a band edge use the band engine instead of vanilla's `update_light` (same rules, no clamp). `server-relight`'s engine does not
  see the bands. Vanilla's `& 0xFF` on the old height in `update_height_map` is kept for vanilla bounds only.
- **Band writes** now light and, with flag 1, call `update_neighbors` (+ comparators). Flag 2 (`changed_blocks`, the packet) and the add / remove callbacks stay WG-D5 / WG-D3.
  Tests that wrote at a chunk edge with flag 3 needed their neighbours loaded now (two D2 tests moved 3 blocks in).
