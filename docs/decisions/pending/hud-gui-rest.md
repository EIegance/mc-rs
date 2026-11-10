## D-pending: HUD-GUI-REST - where the 0.15 ms `gui` of the user's flight records goes (no HUD change landed)

Added (diagnostics only, nothing drawn differently): flight recorder columns `gui_prep gui_vig gui_keys gui_seg gui_items gui_xp gui_tip gui_msg
gui_side gui_chat gui_list gui_f3 gui_screen` (wall-clock, from `frame_log::lap("h_*")` in `Game::render_hud` / `main.rs`; the same laps are
frame-log spans for `walk_bench`), and `MC_FLIGHT_SAVE_AT=<frame>` (a flight capture without the keyboard, for measuring).

Measured (cross build on the PC GPU, RTX 4060 Ti, focus-less, hud_cache_bench scene with the user's HUD options: hotbar 45 / status 50 / crosshair 80,
fancy on; main-thread CPU, median of 5 runs, ms):
- normal survival HUD, cache on: `gui` 0.013 (vignette 0.001, keys 0.001, segments 0.001-0.002 each, held item name 0.003); cache off 0.028.
  A real village world at view 24 (flight capture, wall clock): `gui` 0.010 avg. The HUD itself has nothing left to gain.
- F3 on (classic or modern): `gui` 0.071-0.075, of it F3's text 0.058-0.061 (about 1700 glyph queue entries a frame, one per glyph and layer).
  The two Win32 memory calls are 0.003 of that (cached for 250 ms in a trial: -3 us, not kept).
- chat / overlay message / sidebar / player list: 0.000-0.001 when empty or drawn.
So the 0.135 ms median of "culling 0.7.3.txt" is not the cacheable HUD: it matches F3 open (0.07 CPU) plus wall-clock inflation after the world pass
(cold caches, the render thread running beside). The new columns will show it in the next user record.
Not done: a glyph-run entry (one queue entry per string instead of per glyph) would save perhaps 20-25 us with F3 open only (~1 % of a frame):
judged not worth the risk in the emulator queue ("don't add anything that's not good"). Left to the coordinator.
