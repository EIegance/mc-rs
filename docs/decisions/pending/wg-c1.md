# WG-C1: chunk blending foundations (decisions)

- Code: `mc-worldgen-config/src/frontier.rs` (`Frontier`, region-header scan, `frontier/v<N>.bin`), `store.rs` (`activate` snapshots,
  `load_frontier`, `blend_dir`); `mc-core/src/blend.rs` (`BlendContext`, `BlendSummary`, `distance_field`, `BlendField`, `blend_width`);
  `ChunkSource.blend`, `WorldGenSetup.blend` / `apply_blend`; `Host::publish_worldgen` saves the loaded chunks first. No generator
  change: nothing reads `ChunkSource.blend` yet (C2).
- Frontier = existence bitmap per region file (location tables only), taken at EVERY activation that changes the active version (so
  "undo" = re-activating an older version snapshots again and overwrites that version's file). It is fixed afterwards: the plan says new
  chunks never blend with each other, so "updated as chunks generate" is NOT done; chunks generated later simply are not in it. The
  per-chunk (hash, engine) is not in the frontier file (that would decompress every chunk at activation); it is in the summary
  (`BlendSummary.stamp`, `None` = unstamped vanilla) and read lazily.
- Same-stamp chunks are not foreign: `BlendContext::field` skips frontier chunks whose stamp equals the active one (re-activated
  version, or older chunks of the same config), asking each candidate once, nearest first. An unstamped chunk is always foreign to a
  stamped world (even when the active config is the vanilla preset).
- A loaded world's chunks must be on disk before activation (the scan reads files): `Host::publish_worldgen` calls
  `save_all_chunks` when the hash changes. `WorldGenSetup::publish` alone does not (tests / the app's offline path).
- Summary = per column (z*16+x): natural ground height (skips air, logs, leaves, plants, snow layers, pumpkins/melons, cocoa; player
  blocks cannot be told apart), water surface above it (ice over water counts), ground block id, biome byte, + stamp. Cave openings at
  border faces are NOT stored: the plan continues caves by exact continuation with the old carvers, not from summaries.
- Summaries are built once from the chunk ON DISK (own read-only region reader, no World access, thread-safe), never rebuilt; cached
  in `worldgen/blend/r.X.Z.bin` (`flush()`, nothing calls it on save yet: C2 should hook it into the world save). A damaged cache or
  frontier file = rebuilt / no frontier (never refuses a world).
- Distance field: 5x5 density-grid points per chunk (block = 16*c + 4*i, i = 0..=4; the i=4 row/column is the neighbour's first
  column), euclidean distance to the nearest foreign frontier COLUMN (box clamp), limit 96 blocks (strict), window +-6 chunks, ties to
  the smaller chunk coordinate. `None` when nothing is near: a region-level check, then bitmaps; no chunk is read.
- `blend_width(dH, max_slope, biome_term)` = plan formula, clamp 16..96; constants are C2's to tune.
