# Native render distance up to 80 chunks (RD-80)

User 2026-11-13 (via the coordinator): no new setting. The existing option that allows 32 (`extended_view_distance`, server key
`extended-view-distance`) now raises every limit to 80:

- Video "Render Dist." (Vulkan): slider 2..32 off, 2..80 on (`gfx_options::range_for`, `limit_render_distance`; a file value above 32 is
  limited to 32 while the option is off, so off = today). In-game generic pages and the launcher read the registry row (2..80; the launcher cannot
  know the option, the game limits). The in-game page's notches follow the option (`settings_model::notches`).
- Single-player server: view distance 3..80 (`integrated_start::sp_view_distance`), Far Chunks reads saved chunks up to the render distance.
- Dedicated server: `view-distance` up to 80 with `extended-view-distance=true` (`settings::EXTENDED_MAX_VIEW_DISTANCE`, `ChunkMap::new` assert);
  server manager's `view-distance` field 3..80. Chunk send rate limits unchanged.
- Fill gate radius cap 36 -> 84 with the option on (client `release_held`).

Decisions:
- Server View / `view-distance` stay NextWorld / Restart: the server's view distance is fixed when the world opens. The render slider is live.
- No memory estimate next to the slider unless noted in the report (see the measurements).
- Not a recurring benchmark: `tools/scripts/rd_extreme_bench.py` is a one-off.
