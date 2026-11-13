# Frame-rate fixes (follow-up of framerate-audit.md, 2026-11-11)

Decisions (spec did not settle them):
- Chunk apply (`chunk_apply_cap` on): budget = 0.4 x smoothed frame, clamp 1..12 ms; column cap = 51.2 per ms of frame, min 64 (`game/apply_pace.rs`).
  800 fps = unchanged (1 ms / 64). Cannot equal the 800 fps PC's 800 ms/s of apply per second without a 100 % frame, so 30 fps gets ~360 ms/s
  (10-12x the old 30 ms/s). Setting off: the fixed 1 ms as before.
- Voice: push-to-talk is set from the window's key event (edge only) in addition to the frame sync; the frame sync (settings, roster, places,
  server state) runs every 50 ms of real time (immediately when "no screen" changes). The TCP-fallback pump (`voice_pump`) is still once per
  frame: the encrypted socket writer lives on the main thread, so a time-based pump needs the writer on its own thread (not done; fallback only).
- Meshing: max budget = max(6 ms, 0.4 x frame, <= 14 ms) (`fill_budget::slow_max`); 30 fps 13.3 ms, 60 fps 6.7 ms; frames under 15 ms keep 6 ms.
- Translucent re-sorts: 96 jobs for frames <= 4 ms, scaled by frame length up to 8x.
- Not done (list in report): TAAU history blend, occlusion frame counters, EXACT_PER_FRAME, chunk fade stamp, map re-upload. P-1 bench is not on main
  (only the plan), so no fps-capped fresh-terrain measurement; virtual-time unit tests give the per-second numbers.
