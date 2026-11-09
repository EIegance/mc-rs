# FLIGHT-SAVE-FREEZE and GUI-CLICK-LEAK (client bugs, 0.7.4 playtest, 2026-11-08)

## 1. Flight record save froze the game
- Cause found: `flight::next_stem` built `flight-<date>_hh.mm.ss` and then used `Path::with_extension("txt")`. The stamp has dots, so the
  extension replaced the seconds (`..._hh.mm.txt`): the second save within the same minute found "its" file existing and looped for ever
  (`_2`, `_3` ... all map to the same path). A busy loop on the main thread = a frozen window that Windows kills later; no panic, so no crash
  report. Also a panic auto-save or the crash dump after a key save in the same minute. "Doesn't always happen" = only a second save in a minute.
- Fix: `with_ext` appends the extension; `next_stem` reserves the `.txt` with `create_new` (bounded, never loops).
- Hardening the brief asked for: the key save takes a snapshot of the rings on the main thread (try-lock) and a `flight-save` thread formats and
  writes (the chat line comes back through `take_done`); no emulator-worker sync any more (the GL state texts of the capture frame are waited for
  on the save thread, 2 s at most); the audio report uses try-locks; a poisoned recorder lock no longer kills the recording; a panic in the save is
  caught and reported; the panic hook's save is wrapped so it cannot abort.
- Watchdog (not asked in these words, decision): a `flight-watchdog` thread saves the recorder when the main thread starts no frame for 20 s
  (`flight-<date>-stall.txt`, once per stall). When a thread other than the main one panicked within the 2 minutes before and the stall lasts 45 s,
  it ends the client through `client_panicked` (crash-reports/crash-DATE-client.txt + flight dump), because a helper thread that died is the usual
  reason a main thread waits for ever. A caught helper panic with a main thread that goes on is not fatal (the 1.6.4 server threads catch theirs).
- Not done: the 200-save reproduction on a cross-built client (the cause is deterministic and is covered by a test that times out on the old code).

## 2. GUI clicks reached the game
- Vanilla (`Minecraft.runTick`): the mouse loop's `KeyBinding.set` runs with no screen only; `openScreen(screen)` ends in
  `KeyBinding.releaseAll()`; `Screen.handleInputs` takes the whole queue of a tick that began with a screen open.
- Port: `ctx.mouse_down` / `mouse_right` / `mouse_middle` were set from every window event, so the button still held after the click that closed the
  screen was a held attack (swing, dig of the sign in front of the player, a use). Fixed in `click_gate.rs` + `main.rs` (press with a screen open is
  not held; held buttons are let go while a screen is open; the rest of a tick's inputs after the screen closed are dropped).
- Not changed (vanilla has it, the port does not): the click that re-grabs an unfocused window is ignored in vanilla (`lockMouse` sets the attack
  cooldown to 10000). Not seen in the reports; left alone.
