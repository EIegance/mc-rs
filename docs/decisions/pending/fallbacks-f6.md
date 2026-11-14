# fallbacks F6 (rollback test)

- The older build is simulated by one process-wide hook, `mc_core::fallback::set_older_build`: `block::registered` / `item::registered` answer `None` for every id of
  `fallback::BLOCKS` / `ITEMS`, the "Sonar" tile entity and the Custom Painting read as unknown kinds (kept raw), and `world_file::install` / `current_text` treat those
  ids as ones the build lacks. VOX is simply off in that session (`villagers: None`), as in an older build. Code that matches block ids directly (an observer's
  neighbour update, a piston's push list) still sees the real id: the mask is the registry level, not a second binary. The check "no panic, nothing lost" covers the
  placeholders, the kept records and the world file, which is what a real older build runs.
- No new mob kind exists (every `MobKind` is vanilla), so "new mobs" are the records a rolled-back build meets: a Custom Painting, a villager's `Vox` compound, and an
  entity id nobody knows (`FutureMob`, kept in `foreign_entities`).
- Client mesh check: the client crate is a binary, so a global mask would race its unit tests. The test asserts the predicates the client keys on
  (`is_placeholder_block` / `is_placeholder_item` for every table id in the older build); the mesh of a placeholder is F4's `block_renderer::unknown_tests`.
- The pending ticks are compared by (block, position) only, not by remaining time (the older build's clock runs on).
