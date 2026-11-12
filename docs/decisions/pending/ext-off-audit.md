# Audit: extension effects that leak with the setting off (2026-11-11)

Read-only, about 40 min, no cargo. Scope: the gameplay, world, mob, QoL and backport rows of `crates/mc-settings/src/registry.rs`
(lines 805-1336), traced through `client/src/ext_options.rs`, `client/src/integrated_start.rs`, `mc-server/src/settings.rs` and the
`mc-core` hooks. Not audited: the look-only graphics and perf rows (the screenshot gate covers them), worldgen presets and height, voice,
and DMD / enchanting rework. Those two are default off and have their own off-gate tests (`mc-server/tests/dmd_offgate_*`).

No finding changes vanilla world gen, mob behaviour or Random draws with a row off. Every server-side hook found reads a per-world
field (`World::backports`, `mob_perf`, `deep_rules`, `bedrock_tnt`, ...) whose `World::new` / `HostConfig` default is vanilla (world.rs:1209-1236,
host.rs:1144-1159). The leaks below are process-wide state, the client UI and inconsistent defaults.

## Ranked findings

1. **`illumination_enchant`: the process flag survives a network join.** Confidence high, impact low-medium.
   `integrated_start.rs:88` sets `mc_core::illum::set_active` from the client's own row when a single-player world opens.
   `Remote::new` (`net_client/mod.rs:468-473`) resets the backport flags and Custom Art but not `illum`, and nothing announces the
   remote server's value. After a single-player world with the row on, joining a server with `illumination-enchant=false` still lists
   Illumination books in creative tabs 5/7 (`client/src/backport.rs:290`), and a creative-slot packet hands the server an id-8 enchant.
   The helmet cone (`dyn_lights.rs:271-287`, `ext_options::illumination_enchant`) follows the client's row, not the server's.
   Test: open a single-player world (row on), quit, join a dedicated server with the key false, open creative tab 5 and check for
   no Illumination book. Fix: `illum::set_active(false)` in `Remote::new`, plus an `MCRS|Ext` bit for the server's value.
2. **Controls screen and options.txt show extension keys while their rows are off.** Confidence high, impact low (UI only).
   `ControlsScreen::rows` (`options_screens.rs:325-333`) hides only the sort and deposit keys (inv_sort off). Zoom (index 14), Light
   Overlay (15), Orbit Camera (16), Push to Talk, Whisper and Voice Chat (17-19) stay listed with `zoom_key`, `orbit_cam` and voice off.
   Their clash colouring also marks a vanilla key bound to C, F4 or V red. The doc comment ("seventeen rows") is stale: there are 20.
   `GameOptions` always writes these keys to options.txt (`options.rs:313-321`). Only `vanilla_menus` restores vanilla's 14.
   Test: turn zoom_key, orbit_cam and voice off, open Controls, and expect 14 rows with Done at y=168.
3. **The grid shift-click is honoured server-side without a server row.** Confidence high (the code says so), impact low.
   `mc-core/src/menu.rs:348-357` says the server "honours the button whenever a client sends it". In vanilla `slotClick` (mode 1,
   button 2) does nothing. `craft_shift_into_grid` is a client row, so a dedicated server has no switch to keep this vanilla (hard rule 3,
   and the "SP switch for server extensions" memory). A vanilla client never sends button 2, so no vanilla run changes.
   Test: a raw window click (mode 1, button 2) against `mc_serve` should leave the inventory unchanged.
4. **`modern_trapdoors` defaults differ by layer.** Confidence high, impact low; this is not a vanilla leak.
   The registry (`registry.rs:1031`) and `ExtOptions::default` (`ext_options.rs:353`) default to on. A dedicated server reads off
   when the key is absent (`settings.rs:337`), but `SERVER_DIFFERENCES` (`registry.rs:25-26`) is empty, so the Server Manager can show
   on while the server runs off. Fix: list it, or make `settings.rs` default to on.
5. **Server game logic reads process-wide atomics.** Confidence medium (structural), impact low today.
   These atomics are: the mushroom, sponge, fishing-enchant and block switches plus the mesher set (`bp_ext/mod.rs:37-43`),
   `custom_art::ACTIVE`, `illum::ACTIVE`, and `crafting.rs:491-494` (recipes with no world read `render::current()`). One process holds
   the client and the integrated server. `Remote::new` (`net_client/mod.rs:470`) overwrites the server's set and `integrated_start.rs:88-90`
   overwrites the client's. This is safe only while the two never run at once. A join while an integrated server is still stopping, or
   a future in-process second server, would leak either way. Test: unit-test `Remote::new` with an `IntegratedServer` alive and assert
   that the server's `fishing::enchants_active()` keeps its value.

## Checked clean (off is vanilla; cite for regressions)
- Backports: all hooks gate on `World::backports` (default none). Pane-post collision: `entities.rs:2085`, `explosion.rs:1021`.
  Floor buttons: `mining.rs:972,1344`, `ray_shapes.rs:103`, `redstone_io.rs:96,136,186`. Witch spawn list: `spawner.rs:552`.
  The client mesher set comes from the server's announcement (`net_client/mod.rs:844`), not the client's settings; `main.rs:4804` is
  scenes only.
- `monster_spawn_max_light`: both Random draws are always made, and 7 skips the extra check (`monsters.rs:575-583`).
- `snow_golem_damage` 0 = vanilla 0 (`projectiles.rs:332`). `breakable_bedrock` off leaves `bedrock_tnt` None (`explosion.rs:113`,
  `vehicles.rs:1011`, `tick.rs:254`).
- `deep_hunt` also requires `bounds.min_y < 0` (`deep_hunt.rs:78-84`). `deep_no_portals`: `portal.rs:112,210`.
  `dormant_mobs` / `crowd_push_cap`: `mobs.rs:2863,3396,3443`. With `MobPerf::OFF` there is no push context, and the oracle hosts use OFF
  (`host.rs:1147`).
- `fix_traveller_position`: `dimension.rs:180`, `tracker.rs:1502`. `spectator_mode`: mode 3 reads as survival and every hook
  returns early (`spectator.rs:23-37,48-66`).
- `modern_trapdoors` on the client comes from the server's flag (`net_client/mod.rs:838`, `game/remote.rs:436-452`).
- Enchant tables: Illumination and Luck/Lure join `Enchantment.ALL` only while active (`illum.rs:57-63`, `fishing.rs:55-62`).
- Files: level.dat writes only vanilla keys (`level.rs:318-346`). Backport ids go to `<world>/mcrs/backports.json` (`host.rs:764-771`).
  Spectator stores vanilla `playerGameType`. Loot with no packs takes the 1.6.4 path (`loot_sites.rs:15-33`).
- Server rows are read only when present; when absent they take the registry default (`settings.rs:323-402`).

## Suggested follow-ups (queue, S each)
Fix 1 (reset plus an announcement bit), fix 2 (gate rows by their rows), give 3 a server switch and add it to the
Server Manager, fix 4's default, and add the test for 5.
