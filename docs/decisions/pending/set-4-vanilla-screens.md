## D-pending: SET-4 - Video Settings and Controls back to vanilla's layout in normal mode; Rust Graphics... and the Max FPS slider

What: normal mode (not `vanilla_menus`) draws vanilla's Video Settings list, 14 buttons in vanilla's order (Anaglyph and Advanced OpenGL
back in their places; Use VSync back in its last place). The 2..32 render distance slider stays where Render Distance is (decision 5b.2).
"Rust Graphics..." (decision 5b.6) opens the Extensions > Video page; its Done is `Action::Back`, so it returns to Video Settings.
Controls keeps vanilla's 24 px pitch with sixteen keys (zoom and light overlay added, decision 5b.3).

Why: the fourteen vanilla cells are full, so the Rust Graphics button has no free cell. It sits in the row below the grid, left of Done,
the split Options already uses (Extensions... / Done). That row is `h/6 + 168`, the Done row of vanilla.

Decisions taken here (the coordinator's brief said otherwise on two points; the user's text decides):
1. **Max FPS slider leaves Video Settings.** The brief said "stays (decision 2)", but 5b.2 keeps only the render distance slider and
   Music & Sounds ("everything else non-vanilla leaves the vanilla screens"). With the vanilla cells full, keeping it would mean
   replacing a vanilla button. It is on Extensions > Performance > Frame Rate. Vanilla's Max Framerate button stays and releases
   `fps_limit` when touched (`VideoOptionsScreen::released_by`), so no button looks dead.
2. **Rust Graphics... is hidden in `vanilla_menus`** (parity), like Options' Extensions... (the parity Done stays centred). So the
   oracle scene `menu_video` stays 0.000 % with no mask. The Rust-only scene `xui_video` shows the button.
3. **Controls top**: vanilla's `height / 6` with fourteen keys (parity unchanged). With sixteen keys the top is `height / 6 - 12`:
   vanilla's top would put Done at 252 px, past a 240 px screen (GUI scale 2). Pitch stays 24; no paging was needed.
4. **Render distance release**: no separate release. The Video slider writes `render_distance_gl` itself, and a preset distance removes
   it (`render_distance_edit`), so the Extensions row goes back to its Game Setting notch. Nothing on this screen is dead.
5. **Hover text** of the render distance and Rust Graphics... buttons shows only with Option Hints on (off by default).
6. Done on every screen of the tree is `settings_screens::done_action()` (`Action::Back`).

Options: unchanged. Music & Sounds... and the Extensions... / Done split stay (5b.2); nothing else non-vanilla is on it.

Alternatives: keep the Max FPS slider by dropping a vanilla button (rejected: vanilla's buttons are the point); put Rust Graphics... in
cell 13 and VSync in Anaglyph's cell (the SET-3-era layout; rejected: it drops Anaglyph and Advanced OpenGL, 3b).

Evidence: `video_tests` (4 tests: vanilla fourteen in order; Rust Graphics... opens the Video page and Done is Back; Max Framerate
releases `fps_limit`, a preset removes `render_distance_gl`; hover text only with Option Hints). Scenes `menu_video`, `menu_options`,
`menu_controls` unchanged (parity). Rust-only scenes `xui_video`, `xui_controls`, `vkui_video` (mouse on Rust Graphics...) updated;
`vkui_video_fps` deleted (no Max FPS slider on Video Settings); `vk_ui_shots.py` and `check_vk_ui_live.py` follow.
