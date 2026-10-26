# PERF-3: cached block-entity draw list (client, both renderers)

Decisions (the spec left them open; closest to docs/research/PERF_SURVEY_2026-10-26.md PERF-3):

- No new registry row: the cache rides on `draw_lists` (PERF-1/2, default on, Live, Performance > Frame Rate); off = the old per-frame
  scan. For an A/B of PERF-3 alone there is the dev switch `MC_BE_LIST_CACHE=0` (read once at start; not a setting).
  `MC_LIST_CHECK=1` (PERF-1's check) also compares the cached lists with a fresh scan on every call and panics on a difference.
- Change detection is a version stamp, not a generation counter on the chunk map: `Chunk.block_entities` is now `chunk::BlockEntityMap`
  (a `JavaHashMap` behind `Deref`, plus `stamp`); `insert` / `remove` / `clear` take a globally unique stamp, so every key-set change of any
  chunk is seen without touching the (many) mutation sites. `get_mut` hands out values only and keeps the stamp (nothing replaces a block
  entity by another kind through it; a spawner swapped in that way would be missed by the cached spawner list).
- Per frame the client still walks the chunk map once (`Sig::of`: stamps folded into two order-independent 64-bit sums, no sort, no list)
  instead of sorting every chunk's keys and entity lists; a hash collision of both sums is the only way to be stale (about 2^-128).
- The block test (`has_block_entity` at the position) stays per frame on the cached sorted candidates: a block can change under a
  block entity without any key-set change (the old scan applied it every frame too), so it is not cached.
- `update_chest_shapes`, `render_all` and `spawners_to_display` share the thread's kept `Drawn` (candidates + spawner list); the spawner
  call keeps the `display_serial` test per frame and cleans `SPAWNERS` of forgotten spawners when the stamps changed.
- `View::entity` looks the block entity up by key (`JavaHashMap::get`) instead of a linear find (keys are unique: same entity).
- `tick_tables` (once per game tick) still scans the chunk map; not per frame, left alone.
- Evidence: see the report (cached == scan test over 3000 random steps; 12 block-entity scenes byte-identical off vs on with
  `MC_LIST_CHECK=1`; A/B numbers from `draw_lists_bench.py --knob be_cache`).
