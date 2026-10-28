# WG-QUICK: biome rarity on an existing world, played in singleplayer (decisions)

- Code: `mc_core::worldgen_upgrade` (`enable_worldgen`, `check_enable`, `apply_config`, `activate_version`, `versions_of`; shared `make_backup`), client Edit World
  (`worlds.rs` button 3, `upgrade_world_screen.rs` `Mode::Enable`), World Studio (`main.rs`: "Enable custom world gen ...", "Apply to this world", version line,
  "Activate previous"), `Host::open_impl` (single-player opens the folder), test `mc-server/tests/wg_quick.rs`, `docs/extensions/worldgen/QUICKSTART.md`.
- **No new setting.** The Edit World button needs `world_gen` on (like the upgrade button); the studio buttons need nothing.
- **Enable = sibling function, not a mode of `upgrade_world`**: same backup (`<world>-before-worldgen-<stamp>.zip`, verified byte for byte), version 0 = the vanilla
  config with no frontier, no `bounds.txt` (0..256). Marker `worldgen/enabled.txt` (NOT `upgrade.txt`): a later deep & tall upgrade still works (it takes the "folder, no marker" path).
- **Apply = `WorldGenStore::publish`** (add_version + activate): immutable version, identical config = same version ("nothing changed"), the frontier is snapshot at the activation
  (explored chunks only: version 0 had none). Refused while `session.lock` is fresh / held. The studio applies the DRAFT in the editor (saved or not) and then counts it as saved.
- **"Activate previous"** = the version active before the last apply (kept in the studio session), else the newest below the active one; the editor keeps showing the draft.
- **Singleplayer**: the integrated server already read `worldgen/` when the setting was on (`host_config`); now a single-player world that HAS the folder opens with it even with
  the setting off (the folder was made on purpose; vanilla generation would put a seam into it). Dedicated servers still need `worldgen=true`. Tall bounds: nothing new needed, the
  existing Host wiring (bounds, deep generation, protocol v2 negotiation) is the same path (`net_client/tests/proto2_tests.rs` covers it).
- Studio screenshot: scratchpad `studio-apply.png` (Biomes page, world row with Apply / Active version / Activate previous).
- Not done: the integrated server of a RUNNING world cannot be edited (the studio's live link B5 still works for that); no progress bar for the backup of a huge world.
