# WG-UPG: upgrading an existing world to the deep & tall range (decisions the spec left open)

- Code: `mc-core/src/worldgen_upgrade.rs` (`upgrade_world`, `check`, `warning`, session-lock helpers); `WorldGenStore::create_for_existing_world`; UIs: client Edit World
  screen -> `upgrade_world_screen.rs`, `mc_serve --upgrade-world <dir> [--preset id] [--range tall|min:max]` (the Server Manager's World Gen page runs it), console
  `/worldgen status|upgrade [preset]|upgrade confirm [preset]` (level 4, dedicated only), World Studio "Upgrade to deep & tall world ..." next to an opened world.
  No new settings key: it rides on `world_gen` / `worldgen` (the buttons and the command exist only with the extension on).
- **Backup = one `.zip` next to the world** (`<world>-before-deep-<yyyymmdd-hhmmss>.zip`, entries `<world>/...`, `session.lock` left out), read back and compared byte for byte
  with every file BEFORE anything else is written; a failed backup writes nothing. A folder copy would show up as a second world in the saves list.
- **Version 0 = the world's own vanilla config, and it records NO frontier** (`create_for_existing_world`): every existing chunk is unstamped vanilla terrain, so new chunks
  made by version 0 continue it exactly (no blending against yourself). The first activation of a different config snapshots the frontier (all existing chunks, which are
  foreign to it) - same path as C1. A preset asked for with the upgrade is published right after version 0, so the frontier exists at once.
- **Marker `worldgen/upgrade.txt`** (written last) is what refuses a second upgrade; a world that already has non-vanilla bounds is refused too. A world made with the
  extension at vanilla height (folder, no marker) takes the same path minus creating version 0 (`WorldBounds::upgrade`).
- **"Open elsewhere"**: `session.lock` fresh (< 60 s) or exclusively open (Windows). The server did not write that file before, so `Host` now rewrites it at open and at
  every save (45 s autosave keeps it fresh) and backdates it at `shutdown()` (the next tool need not wait). The console command skips the check (it IS the owner):
  it saves, waits for the chunk IO, backs up, upgrades, and STOPS the server (the loaded world still has the old range; the next start reads the new one).
- **Unstamped chunk's deep band** in a world that has stamps uses the DEFAULT deep config (a later config's `deep` settings are for chunks made after it), not the current one
  (`band_load::deep_generator_for`). Bare worlds without a stamp are unchanged.
- Not done: converting superflat / Nether / End (refused / untouched); a progress bar for huge worlds (the client and Studio run it on a worker thread, no percentage);
  the integrated server of a running singleplayer world cannot upgrade itself (the button is on the Edit World screen, reached from the title menu).
- Void: `world.void_y()` is `min_y - 64` = -192 for -128..512 (WG-D3); the new test drops a pig below the floor in an upgraded world: alive at -150, gone below -192.
