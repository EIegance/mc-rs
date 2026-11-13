# Integration batch 2026-11-12 (12 branches merged onto 976710c30)

- COMPAT 30 -> 31, once: spawn sonar adds block 240 and the `MCRS|Sonar` channel; the suggestion marks and `MCRS|Sort` change channel contents. The branches
  that still carried COMPAT 29 with the "Outdated server" kick text lost to main's no-kick wording (user 2026-11-11).
- Settings page: World Rules held 12 controls with the ruins rows (13 with `sonar_block` and the nav). `world_gen`, `content_packs`, `surface_ruins` and
  `deep_ruins` moved to a new sub-page World Rules > Structures (`PageId::Structures`); the Server Manager lists it under Gameplay. Keys unchanged.
- `LodClient::drop`: main's `close_in_background` (closing marker for a quick rejoin) and seedgen's "seed workers end first" are both kept through
  `LodIngest::close_in_background_after`.
- Custom structure foundation: seedgen/ruins' void-aware condition (`id == 0 || id == void`) with main's `valid_foundation_block` fallback.
- `update_auto` stays file/launcher-only (user 2026-11-12), recorded in `registry-rules-open.md`.
