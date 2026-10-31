# studio-idle-fps (PT10-STUDIO-FPS)

Finding: the Studio did NOT repaint when idle (0.0 % CPU, measured on the v0.6.25 build in the Map, 3D, Side, Builder tabs,
with and without a world). The slowness was per frame: every frame (any pointer move, scroll, hover) cost ~34 ms of UI code,
so moving the pointer over the window gave 25-30 fps and a busy core.

Measured with MC_STUDIO_FRAMELOG=1 (Map tab, a world open, pointer circling over the window):
- sidebar 19.9 ms: `page_stats` (walks every schema instance of the document) for every page, twice per frame.
- map preview 10.4 ms: `MapEngine::want` walked every chunk of the view with two HashSet lookups per chunk each frame, plus
  `loaded()` for the status line.
- pages 2.1 ms, backdrop 1.1 ms (left alone).

After: ui 3.4 ms per frame (sidebar 0.06, preview 0.09), ~220 fps unthrottled.

Fix: page counts are kept per document stamp (editor hash + base + issue count, `ui_pages::set_stats_stamp`; no stamp = count
afresh, as the tests do); `want` skips a view+epoch it already asked all of; the status line counts only when the cache revision
or the view changed. Nothing changes visually; no setting (pure performance, identical output).

Decisions: MC_STUDIO_FRAMELOG is an env switch only (no registry row; it is a debug tool of the Studio, not a game extension).
Not touched: model3d.rs turntable repaints every frame while a mob preview is on the Entities page (it spins by itself, so it is
a live animation); the Map / 3D tabs repaint only while work is pending.
