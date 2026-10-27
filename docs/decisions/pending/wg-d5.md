# WG-D5: protocol v2, negotiation, vertical send window, client chunk store (decisions the spec left open)

- **Channel `MCRS|Proto2`**: the client lists it in its REGISTER; a server whose world has bands announces `[2][min_y i16][max_y i16]` (the world's bounds, checked with
  `WorldBounds::validate`), the client echoes the bytes, which switches that world to v2. Per dimension: a dimension change resets the link (a new world for the client),
  and the next player tick announces again if that world has bands. A vanilla-bounds world sends nothing; a client that never registered gets the v1 packets only.
- **Old peers in a tall world are served, not refused** (PLAN section 3 said "refuse with a message"; the slice text says v1 stays for older peers): they get the core band and
  no band rows (their chunk store and the vanilla packets cannot hold them). Any v1 packet whose y would be truncated (block update, world event, bed) is dropped for them.
- **The core band keeps today's packets for every peer**: 51/56 (16-bit mask), 52, 53 are unchanged and carry rows 0..255 to a v2 client too. New ids 240..247 carry only what
  cannot ride in the old ones (band sections with a signed index, band block changes, DigV2, PlaceV2, UseBedV2, EffectV2). So "v1 byte-identical" holds by construction
  (a test compares a v2-capable and an old client in a vanilla world, id by id). Positions, entity fixed-point ints, moves and explosion records already carry the range
  (tests at y 300 / -50); no new version of them.
- **Window** (`proto2_net::wanted`, constants at the top of the file): deep sections are sent within 64 blocks vertically and 6 chunks horizontally of the player, kept to
  80 / 7; the high band is sent to a player at y >= 32 (kept down to y 16) anywhere in the view distance. Core sections are always sent. At most 8 columns per player and tick; the
  pass runs when the player's chunk / section changes or every 20 ticks. D4's tickets can only narrow this (a band the server did not load is not sent: today every stored band
  is parsed on demand, `ensure_all_bands`). Empty sections are never sent; a section that gets its first block later goes out whole.
- **Band changes** use their own list in the chunk map (`Holder.band_changes`, y does not fit the 8 bits of the vanilla list): 1 row = BlockChangeV2, 2..63 = BlocksChangeV2, 64+
  = the dirty sections whole. A player without the section is poked and the window pass sends it whole. Block entity updates of band rows follow (short y).
- **Light of band rows is not computed or synced** (WG-D4): sections travel with their stored light; the client runs no light update for a band row (D6 draws them).
- **World changes**: `set_block_with_metadata` / `set_block_metadata` of a band row now log into `changed_blocks` with flag 2 (as core rows); the collision scan reads the bands
  (a stored band is parsed first). `ExtBands::remove_section` is new (the client drops sections).
- **Not done / for D3**: `max-build-height` is still 256 on the server, so a dig or place at y >= 256 is refused by `handle_hand_action` (DigV2 / PlaceV2 are decoded and
  routed; D3 owns the limit). Beds above 255 are only shown to the sleeper (UseBedV2). The renderers and the client light know the core band only (D6).
- Band sections are compressed inline (the perf layer's worker pool is for the core packets); a tall world sends few of them.
