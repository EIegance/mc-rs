## D-pending: INTEG-5 (merge of four finished branches)

- Merged: worktree-agent-a2ed0d056246e90d7 (World Studio shell), -aa80e958eaca132d4 (PT9 client), -adb4a8adbe574e38e (PT9 fog/MSAA), -abe2e7fc576cf2280 (PT9 DMD). Textual merges were clean.
- Fix 1: `ext_options::KEYS` length 30 -> 31 (union: main's world_gen + the PT9 non_native_rendering; no key dropped).
- Fix 2: Low-End had 13 controls (main's 8 + PT9's 5 non-native/render-scale rows), over MAX_CONTROLS = 12 (layout test at 320x240).
  Moved Entity Shadows (`entity_shadows`) from Low-End to Video (Video has about 10 of 12). Its SETTINGS position and key are unchanged.
  Open: if the user wants Entity Shadows back on Low-End, Video needs another row moved out first.
