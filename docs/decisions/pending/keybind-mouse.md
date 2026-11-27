# KEYBIND-MOUSE (user bug 2026-11-27)

Every binding can be a mouse button, code = button - 100 (1.6.4 semantics), through `crates/client/src/mouse_bind.rs` + `main.rs`.

- Mouse press with no screen: `button - 100` is held in `ctx.keys_down` (movement, sneak, sprint, zoom, push-to-talk read it) and is
  dispatched as a key press (`App::game_key`, the old `Input::Key` branch, now shared). A press on a screen is the screen's (GUI-CLICK-LEAK).
  Release always lets go. Opening a screen and losing the focus release the mouse bindings (and the attack/use flags).
- Attack / use / pick are plain bindings: `ctx.mouse_down` / `mouse_right` follow `options.keys[0]` / `[1]` (key or button); the clicks
  (`break_block`, `use_item`, `pick_block`) fire from `game_key` on the binding's press. Defaults (-100/-99/-98) behave as before.
  `ctx.mouse_middle` (the orbit camera's drag) and `ui_mouse_down` (screens) stay the raw buttons.
- Controls screen binds any button 0-15 (the High-Res Screenshot key too: a mouse binding has no Shift bit); shows "Button N".
- Container screens: the sort and deposit keys bound to a mouse button (not left/right/pick) act on its press. Vanilla container keys
  (drop, hotbar numbers, inventory-close) stay keyboard-only in screens, as in 1.6.4.
- Decision: push-to-talk bound to a mouse button works with no screen only (mic test in the Voice screen needs a keyboard key).
- No packet / format change: COMPAT not bumped.
