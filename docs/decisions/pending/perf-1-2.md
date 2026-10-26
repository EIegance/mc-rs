# PERF-1 + PERF-2: draw lists and lazy F3 counts (client, both renderers)

Decisions (the spec left them open; closest to docs/research/PERF_SURVEY_2026-10-26.md section 4):

- One registry row for both items: `draw_lists` (default on, Live, `MC_GFX_DRAW_LISTS`), like SOD-19's `region_cull`
  (pure refactors with the same output got a row, default on). Off = the old scans (every slot of the window per pass,
  F3 counts every frame), so the A/B and a mismatch hunt stay possible.
- Page: Performance > Frame Rate. The Performance page is full (12 controls and navs, `a_page_has_at_most_twelve_controls_and_navs`);
  Frame Rate had 5. Move it when the Performance page is reorganised.
- PERF-1 keeps the `visible` closure (`MeshQueue::is_visible`, one `PosMap` lookup per slot that has geometry) instead of a dense
  per-slot visible bit written by `cull_chunks`: flags can change between the opaque pass and the water passes of one frame
  (`reset_recycled_sections`), and the closure stays the exact source of truth. The scan over the whole window (10k-60k slots, mostly
  empty) is what went; the lookups run only for slots with a list.
- Lists: `Listed` in `render_world.rs`: per layer the slots with a list, ascending by rank in `sorted`; patched in `refresh_slot`
  (binary search on rank), made again after every `sort_by_distance` / `reload` (they change the order anyway).
- PERF-2: `count_render` runs when F3 is on, the F6 overlay is on, the phase log is on (the three readers of `render_counts`), or
  `draw_lists` is off. A frame that shows none leaves the old numbers; the frame that shows them makes them first (same order as before).
- `MC_LIST_CHECK=1` compares every pass's list with the scan and panics on a difference (used by the gate).
- Evidence (PC, Vulkan release, `tools/scripts/draw_lists_bench.py`, bench world surface place, 3 interleaved rounds, medians, main-thread CPU ms per frame):
  view 16 off/on: cpu 0.928 / 0.665 (-28 %), terrain span 0.259 / 0.211, water 0.117 / 0.037, count 0.096 / 0;
  view 32 off/on: cpu 3.126 / 2.249 (-28 %), terrain 0.655 / 0.469, water 0.449 / 0.054, count 0.228 / 0.
  Picture gate: view_water, forest, occl_open, n1_mobs, chest_grid byte-identical off vs on (`MC_LIST_CHECK=1`); gui_f3 / alloc_f3 differ only in
  fps / memory / GPU ms text (off vs off differs too), the C: / F: / O: / E: lines are equal. Live `MC_LIST_CHECK=1` runs at views 8/16/32
  (surface, cave) and GL view 16: no mismatch. The terrain span keeps ~0.2 ms at view 16: graph walk, sort, the sink's recording.
- The unrelated `client_light::tests::terrain_through_the_chunk_hooks_equals_a_relight_and_the_view_reads_it` failed once in a full
  parallel `cargo test -p client` run ("overlay chunk" at client_light.rs:613) and passes alone; not touched.
