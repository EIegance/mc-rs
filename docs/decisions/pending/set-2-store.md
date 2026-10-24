## D-pending: SET-2 - one client settings store (`settings_store.rs`), `rust-extensions.txt` format 2, migration (game side)

What: `crates/client/src/settings_store.rs` is the one store of the non-vanilla client settings. `GfxOptions` and `ExtOptions` are views of its
`key=value` map (`gfx_options::resolve_store`, `ext_options::resolve_store`), so the ~40 reading modules are unchanged. `gfx_options::Store`,
the extension store, `GAME_MARKER` writing, `load`/`load_full`/`path_from` and the per-module key-list checks (`KNOWN_KEYS`, `is_*_key`) are gone;
the unknown-key warning asks the registry. `mc-settings` is now a normal dependency of the client.

File: `<game dir>/rust-extensions.txt` (or `--extensions <path>`), header `# Rust client extensions (format 2)`, `# [Page]` comments, registry order,
**only values that differ from the default**, unknown keys (and the dedicated server's) sorted at the end. A value is a default only if it is one for the
renderer the file names AND the one this build runs (a file naming Vulkan keeps `rod_fix=on` in a build without Vulkan). Max FPS / Render Distance have no
default (`Absent`): any value is kept. Saved atomically (tmp + rename); in-game extension edits write at once, graphics edits at `save_if_dirty`.

Migration (3d, game side): when `rust-extensions.txt` has no format-2 header, read `--graphics <path>`, `MC_GRAPHICS` and `<dir>/rust-graphics.txt` (each
once) and the old extensions file; files starting `# written by the game` win over launcher-written ones; drop the defaults; write format 2; copy the
old extensions file to `rust-extensions.txt.old`; rename each graphics file to `<name>.old` (an older `.old` is replaced). Nothing else is deleted.
Step 3 (zoom key from `options.txt`) has nothing to move: 5b.3 keeps the binding in Controls, the registry has only the `zoom_key` switch.
launcher.json's copy (step 2, middle) is the launcher's side (SET-5).

Env: `MC_OPT_<KEY>` beats the old names (the registry's `env_aliases`: `MC_GFX_<KEY>`, `MC_CTRL_SPRINT`, `MC_LAZY_ANIMATION` ...), and for the extension
keys also the launcher's flags; never written back. An in-game edit of a key silences all its variables (before: only `MC_GFX_*`; `MC_LAZY_ANIMATION`
and the extension variables now follow the same rule).

Lists: `settings_store::keys_applying(Live | NextWorld | Restart)` from the registry; `gfx_options::restart_keys` and `ExtOptions::restart_keys`
use the `Restart` rows (renderer, vk_tier, perf_layer). `settings_store::poll()` (frame loop, once a second) re-reads the file when its mtime changed
and feeds the differing keys through the views as edits (`gfx_options::reapply`, `ext_options::reapply`); it waits while an edit is unsaved.
`option_hints` has a reader (`settings_store::option_hints()`) for SET-3.

Known interim gap until SET-5: the launcher still rewrites `rust-graphics.txt` / `rust-extensions.txt` (format 1) and passes flags and variables at
every launch, and only adopts files with the game marker. The game migrates them again at each start (idempotent, `.old` replaced), but values the
player changed in the game are NOT adopted by the launcher any more (the game writes format 2, no marker): the launcher's own settings win at the
next launcher start. Live check scripts (`check_vk_ui_live.py`, `check_vk_terrain_live.py`, `check_early_join.py`) still write `rust-graphics.txt`
(migrated, fine) but `check_vk_ui_live.py` reads it back after game edits: it needs the new file (SET-3 / SET-7).

Alternatives: a `PerRenderer` default per key instead of the file's named renderer (needs the running renderer at write time; rejected: the file would
differ per run); dropping default-equal values at `set` time (rejected: the edit counter and env release need the raw edit; it is filtered in `text()`).

Evidence: `settings_store::tests` (migration of the sample files: every key of the code is in the samples, resolved options before == after, every old
key written or at its default, `.old` files; game-written beats launcher-written; unknown keys; flag / variable graphics files; only non-defaults;
renderer-dependent defaults; default change; env aliases + MC_OPT; registry lists; re-read; process-wide edit + reload) and the adapted `gfx_options`,
`ext_options`, `gfx_rows` tests.
