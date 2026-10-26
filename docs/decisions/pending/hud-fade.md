# HUD-FADE: HUD opacity and idle fade (decisions taken by the builder)

Spec: user 2026-10-25. Keys in `crates/mc-settings/src/registry.rs` (page Quality of Life > HUD), logic in `crates/client/src/hud_fade.rs`.

1. **New sub page "HUD"; the FPS Counter row moved to it.** Quality of Life held 12 controls already (9 rows + 3 sub pages), so a fourth
   sub page needed a free slot. `fps_overlay` (a HUD element, key unchanged) moved from Quality of Life to HUD. Nothing else moved.
2. **Chat is excluded from the idle fade.** Its slider (`hud_opacity_chat`) multiplies the vanilla chat opacity (`chat_opacity * 0.9 + 0.1`
   times the slider); the 180/20 tick vanilla timing is untouched. At 100 % the chat code is vanilla's.
3. **What counts as a change** (fingerprints, `GameGui` side in `Game::hud_fingerprints`):
   hotbar = the nine stacks (id, count, damage) and the selected slot; status = health, blink, max health, absorption, food, armour,
   experience bar pixels and level, the four colouring effects, air while under water, a mount's health, the horse jump charge;
   crosshair = the block the crosshair is on and the arm's swing progress (attack, place, mining). Saturation and the low-health jitter do not count.
   The held item's name and the count / damage bar of the items belong to the hotbar. The boss bar, the overlay message, the scoreboard and
   the player list are not touched.
4. **Time base = the client tick counter (`gui_ticks`)**: a paused game does not fade; a counter that goes back (new world, reconnect)
   shows everything again. Fade is linear over `hud_fade_time` seconds after `hud_fade_delay` seconds (defaults 10 s and 2 s; 1-60 / 1-10).
5. **Link toggle (`hud_opacity_link`, default off)**: with it on, an edit of one opacity key sets the other three to the same word (in
   `gfx_options::edit_many`); switching it on changes nothing until the next slider move.
6. **Alpha test off while a part is translucent** (it would cut a part at 10 % alpha); the crosshair keeps it and scales its colour instead
   (its blend function inverts the picture under it). A part below an alpha byte of 4 is not drawn at all.
7. **Screens scenes** `hudfade_*` use `hudstate=...;idle:<ticks>` (a Rust-only key of `hud_scene.rs`) to pin the idle time in a still frame.
8. Vulkan: no renderer code changed; every call is a `glColor4f` / blend / alpha-test state the emulator already carries. The native
   item path (`item_path=native`) was not run with a translucent hotbar.
