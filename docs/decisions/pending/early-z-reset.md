# Early-Z Terrain one-time reset to auto (user 2026-11-14)

User: "do a one time override to every user's Early-Z Terrain to auto so everyone gets what they should have on."

## What
- New shared mechanism in `mc_settings::file`: `migrate(map)` + `MIGRATION_KEY = "settings_migration"` + `MIGRATION_LEVEL = 1`.
  Level 1 sets `vk_solid_split=auto` (whatever it was) and records `settings_migration=1` in `rust-extensions.txt`.
  Future one-time resets add a `level < 2` step and bump the level; there was no earlier migration / settings-version mechanism for values
  (the format-1 -> format-2 migration is a file-format one and stays as is).
- The marker is a key the registry does not list, so it is kept at the end of the file by `text_of`, by the game's store and by the launcher's.
- Client: `settings_store::migrate_once` called in `init` after `open` (so the format-1 migration and the launcher.json copy run first and are
  overridden too). Launcher: `ExtStore::migrate_once` called after `ExtStore::open` in `main.rs`. Whichever runs first writes the marker; the
  other sees it and does nothing, so a later on / off choice (in either) sticks.
- `MC_GFX_VK_SOLID_SPLIT` still wins at runtime (the migration only edits the file).

## Choices
- Per file (= per profile / game dir that has its own `rust-extensions.txt`, also `--extensions <path>`), not per machine.
- A fresh install (no file) also gets the marker written (file holds only `settings_migration=1`): otherwise its first on / off choice would be
  reset at the next start. `open` itself is unchanged (no write there), so the old open tests keep their meaning.
- `auto` is the default, so it is not listed in the file; the reset therefore shows as the key disappearing.
- No `COMPAT` bump: no block / item / packet / world-format change.
