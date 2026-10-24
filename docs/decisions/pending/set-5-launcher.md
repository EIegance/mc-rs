## D-pending: SET-5 - the launcher's Extensions tab from the registry; one file, `rust-extensions.txt` format 2, both ways

What: the launcher's Extensions tab is a two-pane page built from `mc-settings` (`extensions_tab.rs`): a plain category list on the left (the sub-pages indented,
one click each), the page's rows on the right with the registry's labels in the game's order (Toggle = checkbox, Choice = drop-down, Slider = slider with its
unit and its extra notches Game Setting / Off / Unlimited, FogCurve = a text box that refuses an invalid curve), a Defaults button by the title (removes the page's
keys), no description lines, the registry's one-sentence hint as hover text only with Option Hints on. Rows of the renderer that is not selected are greyed
(status line `Needs the Vulkan renderer.`, as in the game); a row whose `needs` toggle is off is greyed; Render Distance / Graph Culling are one row that edits the
key of the selected renderer. Vulkan rows are hidden when the build list has no Vulkan client; a page whose rows are all hidden loses its list entry (Vulkan),
a page with a visible sub-page stays (Advanced > Flight Recorder). The Flight Recorder page keeps the captures folder button and the newest captures.

File: the launcher reads and writes only `<run/client-rust>/rust-extensions.txt` (`ext_store.rs`): written at once on every edit, atomically, non-defaults only,
unknown keys kept, re-read when its mtime changes (every 0.5 s while the tab shows, and before every edit so a game edit is never overwritten). The game's own
store and the launcher's share one format module, `mc_settings::file` (parse, `same_value`, `is_default`, `text_of`, `write_atomic`, `option_variables`), so
the two cannot drift. The launch command carries `--extensions <path>` and no option flag or variable; the launcher removes every option variable
(`MC_OPT_*` and the registry's old names, `MC_GRAPHICS`) from the game it starts, so the file is the only say. `--stats-dir` stays (a path, not an option).
`Settings` (launcher.json) keeps only username, build, memory, port, join, profile, texture pack and the launcher's look; `GraphicsSettings`, the extension
fields, `ext_file.rs`, the marker adoption and ~900 lines of duplicated constants are gone.

Build features without running the client: the client keeps `mc-rs-feature:vulkan;` / `mc-rs-feature:perf-layer;` as bytes in its executable (`MARKER_*` in
`main.rs`, kept by `black_box`); the launcher scans the executable once in a background thread (`build_features.rs`). Running `mc-client --print-features` was
rejected: an older client without the flag would open a window. Without a client found there is no Vulkan client and no known performance layer: a value counts
as a default only if it is one for every build it may be (`occlusion_culling=on` stays in the file until the build is read).

Migration (3d steps 1, 2, 5; `ExtStore::open`, `legacy.rs`): when `rust-extensions.txt` has no format-2 header, lowest first: the launcher-written
`rust-graphics.txt` and old `rust-extensions.txt`, then the copy in `launcher.json` (read as raw JSON, mapped to file words through the registry, an
unaccepted value dropped), then the files with the game marker (the newest values). Defaults dropped, format 2 written, the old extensions text copied to
`rust-extensions.txt.old`, `rust-graphics.txt` renamed `.old`; nothing deleted. A `launcher.json` without the three keys the launcher always passed with its own
default (`LAUNCHER_DIFFERENCES`: `stats_per_world` on, `occlusion_culling` on, `render_distance` 12) stands for those values. After a written migration the launcher
saves `launcher.json` at once without the options (a later reset of the file cannot bring old values back); a failed write leaves it and tries again next start.

Alternatives: keep `GraphicsSettings` as a typed migration reader (rejected: 600 lines for a one-time read; the JSON mapper is data tables checked by the
registry's `accepts`); a `--print-features` flag (above); a confirm dialog for Defaults (the mockup has a plain button; the game's confirm screen is SET-3's).

Evidence: `ext_store_tests.rs` (launch command, migration of the two sample files, of the old launcher.json sample (same values), of both together, precedence,
the launcher's own defaults, file shape, renderer / build dependent defaults, Defaults, game <-> launcher round trip, a build that becomes known),
`extensions_tab_tests.rs` (page list = registry tree, rows = the game's labels in order, hidden / greyed rules, slider notches for every slider, fog curve
check, every page draws for four renderer / build cases), `build_features` (marker across a read boundary), `mc_settings::file` tests. Not run: the live game
check (`check_vk_ui_live.py`, adapted to the new file) needs a GPU build of the client with the SET-3 screens.
