# Native render distance up to 80 chunks (RD-80)

> Superseded 2026-11-16 for the switch part: no `extended_view_distance` setting any more, the slider goes to 80 directly (`rd80-no-toggle.md`).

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
- (Removed 2026-11-16, see rd80-no-toggle.md.) The slider showed a memory estimate "~N GB" (RAM + VRAM) above 32 chunks, fitted to the measurements below.
- Not a recurring benchmark: `tools/scripts/rd_extreme_bench.py` is a one-off.

## Measurements (PC, RTX 4060 Ti, 1280x720 offscreen-free window, frame limiter off, camera standing at the bench world's spawn, world loaded from the save, 2026-11-13)
| RD | columns | load from spawn | fps p50 | main CPU ms | render thread ms | GPU ms | RAM peak | VRAM peak |
|----|---------|-----------------|---------|-------------|------------------|--------|----------|-----------|
| 32 | 4225 | 7 s | 960 | 0.73 | 1.03 | 0.96 | 1.6 GB | 2.2 GB |
| 48 | 9409 | 13 s | 591 | 1.49 | 1.24 | 1.15 | 2.9 GB | 4.0 GB |
| 64 | 16641 | 26 s | 231 | 3.34 | 2.81 | 1.69 | 4.4 GB | 7.1 GB |
| 80 | 25921 | 36 s | 108 | 6.86 | 5.21 | 6.57 | 7.6 GB | 10.0 GB |
First generation of the 80 window (integrated server, "Can't keep up" while it fills): 516 s, 185 MB of region files; RAM peak 13 GB, VRAM 10 GB then.
Nothing broke up to 80. First limits: video memory (10 GB at 80, more than an 8 GB card has) and the main thread (6.9 ms) / GPU (6.6 ms on a
fast card; a weak iGPU will not hold 30 fps past about 32-48). The slider shows "~N GB" above 32 (RAM + VRAM, `rd_state::memory_estimate_mb`, fit of this table).
Stress suite parameters: `tools/scripts/rd_extreme_bench.py` (gen once with `--view 80`, then `run --views 32,48,64,80 --warm 4000`): `extended_view_distance=on`,
`render_distance=N`, `MC_INTEGRATED_VIEW=N`, `MC_GPU_TIMER=1`, `terrain_path=native`, `lod` off, camera still, 4000 ticks, saved world (first load generates).
