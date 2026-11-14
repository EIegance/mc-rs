# Fallbacks F4 (client unknown visuals), decisions

- New client module `fallback_look.rs`; every entry point answers `None` for an id this build registers, so known ids keep their rows, pictures and meshes.
- Blocks: `backport_blocks::render(id)` (the one row lookup of the mesher, particles, mesh cost) falls back to `fallback_look::render` for `fallback::is_placeholder_block`: standard cube (type 0, layer 0,
  `solid_render`, full shape), the `mcrs_unknown` sprite on every face / metadata. Its sprite index is `0xFFFF` (above the backport sprites), resolved in `backport_blocks::sprite_name`, so no
  manifest row and none of the backport sprite tests change. Being a plain cube it joins the buried-cube cull and neighbours cull their faces against it.
- Atlas: the sprite (`mc_core::fallback::unknown_sprite()`) is stitched into the block atlas as a generated sprite, i.e. after every other one, so no known sprite moves (as the Custom Disc layers).
  Not in the item atlas: an unknown item draws it flat from the block atlas (`atlas: 0`, like the flowers).
- LOD: unknown ids are skipped when `lod_tables::build` makes its tiles (the LOD keeps drawing nothing for them; tile numbers of known blocks do not move).
- Items: `item_render::gui` / `block_gui` fall back to `fallback_look::item_gui` / `block_gui` (ids 174..=255 and 2300.. only, as `is_placeholder_item`): the sprite flat, a block-range id as the cube.
  Name "Unknown item <id>" (`fallback::unknown_item_name`, English only, no lang key). One leaked `ItemGui` per id met (bounded by ids in play). Inventories, hotbar, held item, item frames and
  dropped items all go through these two functions.
- Entities: an AddMob / AddEntity type the client does not draw (`mob_kind` / `object_kind` None) becomes a marker: an item entity of the unknown icon (`MARKER_ITEM` 32000), kind `"unknown"`,
  hidden from nothing, moved by the server's packets only (`tick_items` skips it, synced data and rebuilds ignore it), removed by packet 29. No nameplate. Side effect: a vanilla type
  the client never drew (e.g. 74) now shows as the marker instead of nothing.
- No COMPAT bump (no packet, id or format change). No screenshot: nothing could be built on the PC (never cargo there).
