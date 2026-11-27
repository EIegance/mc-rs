# settings-audit-1127 - every extension setting does what it says (read-only audit, origin/main aef3f24ec)

Scope: all 365 rows of `crates/mc-settings/src/registry.rs` (230 client, 121 integrated, 14 dedicated-only), their readers in client /
mc-server / mc-host / server-manager / launcher, the in-game screens' apply logic, the design-doc defaults. Builds on the 11-22 and 11-25
audits (`U:/mcwt/reports/settings-audit-1122.md`, `fable-settings-1125.md`, `settings-audit-fixes.md`): their findings are fixed and
not repeated. The Deep's dust is out of scope and untouched.

## Method (per row, scripted then read)
- Rows parsed from `SETTINGS` (key, default, apply, side/server key, view, shown, needs, range, hint).
- Client: every Ext row -> its `ExtOptions` field -> readers outside `ext_options.rs` (or its accessor fn, all 30+ called); every Gfx row ->
  its `GfxOptions` field -> `apply_live` / `vk_backend` apply diff / readers; Store rows -> literal key readers (lod_cfg, voice, orbit_cam,
  inv_sort, mouse_tweaks, hud_fade, sound_category, settings_store, backport). Live claims checked against start-only reads
  (`gfx_options::get()` users: frame_limiter / limiter_point / lazy_animation are re-applied live; renderer, gl_no_error_context, hdr Restart).
- Server: every integrated `server_key` and dedicated key -> `mc-server/src/settings.rs` read, literal default, clamp; compared with the
  registry default and range (script). SP side: `integrated_start.rs` `host_config` / `with_server_rules` / `setup` per field.
- Server Manager: `mc-host/src/props.rs::extension_rows` + `server-manager/src/ext_groups.rs`. Launcher: `extensions_tab.rs`, `legacy.rs`.

## Row census (verdict per group; rows not named below are OK: read, default = code = dedicated default, apply time true)
| Group (rows) | Read at | Live? | SP switch | Verdict |
|---|---|---|---|---|
| Video/Details/Fixes/Fog/Sky (44) | gfx_options apply_live, clouds_far, atmos_client, shine, chunk_fade | yes | n/a | OK; `chunk_fade_in`, `chunk_fade_time` dead (F8) |
| Performance/Advanced/Vulkan (47) | ext_options accessors, vk_backend apply diff (`vk_backend.rs:920-1050`) | as declared | n/a | OK (Restart rows say so) |
| Low-End/Particles (14) | particles/mod.rs, gfx PARTICLE_GROUPS | yes | n/a | OK |
| Sounds/Villager Sounds (16) | sound_category.rs, mc-core villager_sound.rs | yes | n/a | OK; label dup (F7) |
| Voice client (15) | voice/mod.rs Settings (engine reopens on device change) | yes | n/a | OK |
| LOD (13) | lod_cfg::params (store generation cache) | yes | n/a | OK |
| Shine/HDR (9) | shine.rs, hdr.rs | yes/Restart | n/a | OK (tint/bloom FileOnly, unbuilt) |
| QoL/Camera/HUD/Overlay/Sorting/MT (46) | gfx/store readers | yes | n/a | **F1** light overlay default |
| Integrated world rules, mobs, caps, vox, ench, DMD (64) | settings.rs:396-500 / integrated_start.rs:174-246 | NextWorld | yes, same default | OK; hint F9 |
| Voice on LAN + Custom Art SP (19) | settings.rs voice_config / art_config via sp_server_props | NextWorld | yes | OK |
| Backports (46) | mc-backports from_settings / from_server_props | NextWorld/Live | launcher-only (user) | OK |
| Dedicated-only (14) | settings.rs:438-500, netio | Restart | documented gaps (11-25) | **F4**, F5 |
| Hidden FileOnly (10) | still parsed, migrated (`file.rs:178-199`) | - | - | **F2** (Manager lists one) |

## Findings (most severe first)
| # | Where | Impact | Fix | Size |
|---|---|---|---|---|
| F1 | `registry.rs:1224` `light_overlay_red` default `0`, `light_overlay_source` default `block` (+ code defaults in `client/src/light_overlay.rs`) | The overlay shows the MODERN rule (red only at block light 0) in a 1.6.4 game whose monsters spawn up to light 7 (`EntityMob.isValidLightLevel`: `getBlockLightValue` = max(block, sky - darkness) <= rand(8); our `monster_spawn_max_light` default 7). A cave lit to 1..7 reads green and still spawns mobs. The hint is honest ("0 is the modern spawn rule, 7 is 1.6.4's"); the default contradicts the game. No user decision recorded (EXT-LIGHTOV D-pending, archive 2026-10.md:3232, porter's pick). | **Ask the user**: (a) default 7 + Block + Sky (1.6.4-correct) [rec] (b) keep 0/Block. If (a): change both rows and the code defaults. | S |
| F2 | `mc-host/src/props.rs:88-124` `extension_rows` has no `Shown::FileOnly` filter | The Server Manager still lists **Sonar Block** (`sonar-block`, hint "not built yet"), which the user hid until SN-3 (V2-PLAN answer 3; launcher and game hide it). Any future FileOnly server row leaks the same way. | Skip `s.shown == Shown::FileOnly` rows in `extension_rows`; the server keeps reading the key. | S |
| F3 | `tools/scripts/gen_settings_doc.py` -> `docs/ref/SETTINGS.md`; `docs/guides/PLAYER-GUIDE.md:79,112,154,162-163,679` | Generator fails (`--check`: "unknown row method .ext()"), so SETTINGS.md is frozen at 11-23: 347 of 365 rows, `chunk_fade_in` "Chunk Fade-In, default off", Sonar listed. PLAYER-GUIDE (11-19) still tells players about Uncapped FPS, Far Block Chips, Potion Swirls, Terrain Fade-In, Chunk Fade-In (all removed or hidden 11-25). The user will run this build for months without a developer: the guide is the manual. Nothing gates either file. | Teach the generator every builder method of `lib.rs` (`.ext/.store/.parent/.part_of/.dedicated/.integrated/.shown/...`), regenerate, add `gen_settings_doc.py --check` to `preland.py --quick`; rewrite the guide's settings tables from the registry (hidden rows out). | S-M |
| F4 | `mc-server/src/settings.rs:468` (`ragdoll-mob-death-odds` clamp 0..1_000_000) and `:474` (`max-pending-per-ip` clamp 0..10_000) vs registry `:1455` (0..10000) / `:1858` (0..100) | Server accepts values the Manager flags "Outside 0..N" (`props.rs::check`) and the SP/client clamp refuses (`RAGDOLL_ODDS_RANGE` 0..10000): one key, two ranges. | Clamp the server to the registry's ranges (server side only; vanilla keys untouched). | S |
| F5 | `voice-enabled`: registry `:1876` default `false`, `mc-host/src/profiles.rs:161` writes `true` into a NEW profile | Manager "Defaults" on the Media group (`ext_groups.rs:118`) turns voice OFF on a new profile; the "changed" marker shows on every new profile. Semantics are correct for an absent key (off), so this is cosmetic. | No change recommended; note only (or skip `voice-enabled` in group reset). | - |
| F6 | `server-manager/src/ext_groups.rs:15` World group blurb "... content packs, ruins, ..."; `:21` Admin "Logging, recorder" | Ruins rows were removed (moved to World Studio, `file.rs:116-117`); no server recorder row exists. Text describes settings that are not there. | Blurbs: drop "ruins" and "recorder". | S |
| F7 | Labels: "Voice Chat" = `sound_voice` slider (Music & Sounds) + `voice_enabled` toggle (Gameplay) + `voice-enabled`; "Guards" = `sound_villager_guards` + `vox_guards`; "Sky" = `sky` + `sky_path`; "Music" = vanilla Options slider + `sound_music` (multiplied) | In search results and side by side the same word names different things; two Music sliders that multiply. All have correct hints (hints off by default). | User call; rec relabel only `sound_voice` -> "Voice Volume" and `sky_path` -> "Sky Path" (button width test). Leave Music (QoL decision). | S |
| F8 | `chunk_fade_in`, `chunk_fade_time` (`registry.rs:424-436`, FileOnly) + `lod_cfg.rs:62,99` `Params.fade` | Dead by the user's 11-25 decision (nothing fades in); `Params.fade` is read by nobody. Harmless, hidden. | Info only; optional: delete the dead `Params.fade` field. | - |
| F9 | `tick_limit_to_view` hint "off ticks vanilla's full radius of 7" (`lib.rs:2185`: off = the Simulation radius) | Wrong when Simulation is not 7. | Hint: "off ticks the whole Simulation radius (vanilla's 7)". | S |

Checked and clean (new this round): every Int row's dedicated literal default equals the registry default (script over settings.rs, 81 keys + 45
bp via `from_server_props`); every dedicated clamp equals the registry range except F4; `server.properties` keys read by the server are vanilla or
registry rows (only `ca-quota-mb`, a migration); greyed `chunk_send_rate` without the performance layer is really ignored
(`mc-server/src/lib.rs:142-165`); SP/remote toggles of illum / custom art / sonar are reset per connection (`net_client/mod.rs:468-513,974`);
voice device, LOD threads/cache, orbit, sorting, villager sound rows re-read live; out-of-range file words are clamped (ext) or fall back to the
default with a warning (gfx, store `accepts`); launcher no longer sets env overrides (`legacy.rs` migration only). Defaults match the recorded
decisions (look rows on: each decided, archive 2026-11.md:8016; `entity_parallel` off, `vk_gpu_pose` on, `lod` off, backports on).

## Fix packages (disjoint files; each a builder brief, feature lane, `preland.py --quick`)
**FP-A Server Manager rows (F2, F6).** Files: `crates/mc-host/src/props.rs`, `crates/server-manager/src/ext_groups.rs`. In `extension_rows`
skip rows with `s.shown == mc_settings::Shown::FileOnly` (listing only: the dedicated server still reads the key, and a file that
still has the key keeps it). Fix the two group blurbs. Test (props.rs tests): every
`extension_rows()` key belongs to a row that is not FileOnly, and `sonar-block` is absent; keep `server_keys()` coverage assert by exempting
FileOnly keys. ext_groups test: no blurb names a word "ruins".

**FP-B Server clamps (F4).** File: `crates/mc-server/src/settings.rs` only. `ragdoll-mob-death-odds` clamp 0..10_000, `max-pending-per-ip`
clamp 0..100 (registry ranges). Test (settings.rs tests): a table test over every dedicated/integrated SLIDER row of `mc_settings::SETTINGS`:
write `server_key=<max+1>` and `<min-1>` into a `ServerProperties`, read `DedicatedSettings`, assert the value lands at max / min (skip rows
with a low notch whose file value is 0 handled as Auto, e.g. chunk-send-rate); at least ragdoll 50000 -> 10000, pending-per-ip 500 -> 100.

**FP-C Settings docs (F3).** Files: `tools/scripts/gen_settings_doc.py`, `docs/ref/SETTINGS.md` (generated), `tools/scripts/preland.py`
(add the `--check` step to `--quick`), `docs/guides/PLAYER-GUIDE.md` (settings tables and the low-end tips at :679 from the registry: no
FileOnly rows, current labels and defaults). Test: `python -I tools/scripts/gen_settings_doc.py --check` exits 0 and preland runs it;
grep of the guide finds none of: Uncapped FPS, Far Block Chips, Potion Swirls, Terrain Fade-In, Chunk Fade-In.

**FP-D Registry text and the overlay default (F1 after the user's answer, F7, F9).** Files: `crates/mc-settings/src/registry.rs`,
`crates/mc-settings/src/tests.rs`, `crates/client/src/light_overlay.rs`. If the user picks (a): `light_overlay_red` default 7 and
`light_overlay_source` default `both` in the rows and in `light_overlay.rs`'s defaults (`settings_registry_tests::the_registry_keeps_the_games_defaults`
then pins them equal); a file that already says `light_overlay_red=0` keeps it. Relabel `sound_voice` "Voice Volume" and `sky_path` "Sky Path"
(if the user agrees, F7); `tick_limit_to_view` hint as F9. Test: mc-settings test asserting the two defaults and that no two rows shown in the game
share a label except the `Shown::With` pairs (allow-list "Guards" if kept). Regenerate SETTINGS.md if FP-C landed first.

Ask list for the coordinator (questionnaire): F1 (a/b), F7 (relabel two rows / leave). F5, F8: no action.
