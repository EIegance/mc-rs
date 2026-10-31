# Max Framerate slider in Video Settings, Frame Rate page back on the hub (user 2026-10-31)

- The Frame Rate page was never deleted: SET-3 (3cfbf13f5) put it under Performance (Extensions > Performance > Frame Rate) and
  SET-4 (0199b0c22) took the Max FPS slider off Video Settings, so the cap was three clicks deep. It is now a button of the Extensions hub
  (a top page, second after Video), two clicks from Options. Rows unchanged (Max FPS, Frame Limiter, Limiter Point, Background FPS, Uncapped FPS).
- Video Settings: the vanilla "Max Framerate: Max FPS / Balanced / Power saver" button is ALWAYS the slider "Max Framerate: N fps" (10 to 260 in
  steps of 10, top stop "Unlimited"). User decision: no setting, no env switch, no way back to the vanilla button.
- One source of truth: the `fps_limit` key (`crates/client/src/fps_slider.rs`); the slider and the Frame Rate page's Max FPS slider edit it
  live. No key = no cap chosen = Unlimited. The old `framerateLimit` of options.txt (Balanced 120 / Power saver 35) is ignored, so existing
  files that never set a cap are Unlimited too. The title screen keeps vanilla's 35 cap.
- The chunk-compile budget of `renderWorld` (`update_chunks`) follows the key: no cap = one call a frame (the old "Max FPS"), a cap = the budget at 120 fps.
- Parity: scene `menu_video` (vanilla_menus=1, compared with the original) now differs only by this button; its box is on the scene's `mask=`
  line (the documented per-scene allow-list), not an env switch. Not re-run here (coordinator's gate).
- `check_vk_ui_live.py` steps follow the new hub path (Frame Rate... from the hub).
