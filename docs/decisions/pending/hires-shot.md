# hires-shot (High-Res Screenshot, Shift + F2)

Decisions not settled by the brief:

1. **Slider = 8 named notches.** The registry slider is `screenshot_scale`, min 100 / max 400 / step 25 / `file_div` 100 (file word `1.25`, `2`...).
   The in-game row (`settings_model::notches`) has exactly the 8 steps (1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4x, labelled `2x`); the launcher's generic
   slider moves in quarters and the game snaps any word to the nearest of the eight (`hires_shot::percent_of_word`).
2. **Key = one binding with a Shift bit.** `key.hiresshot` stores the LWJGL code | `1 << 10` (Shift needed); default F2 | Shift = 1084.
   Controls shows `Shift + F2`; rebinding: Shift / Ctrl alone only start the combination, the next key is bound with Shift if held; a mouse
   button leaves the row waiting; Escape takes the binding off. A binding without the Shift bit fires with or without Shift. Rebound to plain
   F2 it wins over the vanilla F2 shot; otherwise plain F2 is untouched and Shift + F2 never also takes F2's picture. With the GL renderer or
   in the parity menus the key is off and Shift + F2 is plain F2.
3. **The high-res frame replaces the next frame** (not presented: the window keeps the last picture for one frame; the game ticks as usual).
   The frame runs the normal `frame()` code with `display_*` x scale; the GUI is measured on the window size (`hires_shot::gui_base`), so
   its units, layout and hover are unchanged; the enchanting table's book viewport and the lines' widths (`emu::set_pixel_scale`) scale.
   LOD detail is in 1080p units (focal 771), so it needs nothing.
4. **No tiling.** A size beyond the device's image limit or 60 % of the largest device-local heap (48 B per pixel planned), or a failed target
   allocation, goes down the steps (4x -> 3x -> ... -> 1x) and the chat line says `(4x was too large for the graphics card, saved at 3x)`.
   Memory that fails later inside the emulator's own per-size targets (AA / render scale) is not caught: the estimate is the guard.
5. **File**: `<vanilla stamp>_<scale>x.png` (`_2` when taken), RGB, fast PNG compression, written as `.part` then renamed, on a thread of its
   own; the chat line `Saved screenshot as <name>` comes when the file is complete; the game waits (60 s) for a writer at exit.
6. Test hook: `MC_HIRES_AGES=<tick>:<scale>:<file>,...` (scripted games) and, with `--scene --screenshot`, the same entries (tick ignored) are
   drawn before the normal picture.
7. Registry: tree page Camera (the Quality of Life page was full at 12), game page Interface > Screens, Vulkan only (`.vk()`). No `COMPAT` bump: no packet, block or item changes.
