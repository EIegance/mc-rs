# Extensions

Part of the project handbook (`docs/handbook/README.md`). Checked against `crates/mc-settings/src/registry.rs`, the
generated `docs/ref/SETTINGS.md` and `docs/extensions/` at commit `ed83f181a` (2026-11-27); the rows for work landed later that day (Pause When Empty, mouse-button bindings, GPU-reset relaunch, LOD water, remote manager fixes) were added at `b2b1c6d3b`.

An **extension** is any behaviour that differs from vanilla 1.6.4. Each one sits behind its own setting; with the
setting off the code runs the ported vanilla path. This file lists every extension family: what it does, its main keys
and defaults, where the code is, its design doc and its state. It does not repeat every key: the complete table of the
358 visible keys (labels, ranges, env names, live/restart, GPU cost) is the generated `docs/ref/SETTINGS.md`
(`python -I tools/scripts/gen_settings_doc.py` rewrites it from the registry; never edit it by hand). Nine more rows are
`Shown::FileOnly` (read from the file, on no screen), for example `sonar_block`.

To find every reader of a key: `grep -rn '"<key>"' crates` (client key, `snake_case`) and
`grep -rn '"<server-key>"' crates/mc-server` (server key, `kebab-case`, set with `.integrated("...")` in the registry).

## 1. Rules that shaped every extension

- **The owner decides each default.** Look-changing graphics features default OFF; lossless performance options default
  ON; gameplay features were set by the owner one by one (some are ON, e.g. backports, villagers, mouse tweaks).
- **Extensions keep vanilla text.** Extension UI reads like vanilla by default; extra hint text is an off-by-default
  option (`option_hints`, `enchanting_hints`).
- **Every extension is an in-game setting too** (not only in the launcher), and graphics options apply live.
- **Server-side extensions have a single-player switch** with the same default (`.integrated("server-key")`).
- Server keys are read from `server.properties` only when present and never written into it, so a vanilla server file
  stays vanilla (see [crates/server-and-net.md](crates/server-and-net.md) section 7).
- **No vanilla compatibility needed for new work**, but a vanilla client must still be able to join a server whose
  extensions are off, and older Rust clients get stand-ins (`fallback.rs`, `COMPAT`).
- Villagers show what they are doing through visible behaviour only, never text or GUI. The Deep's void dust and fog are
  wanted. Connected textures are one on/off switch. Details in [PROCESS.md](PROCESS.md) section 6.

## 2. Gameplay (server-side rules; also run by the integrated server)

| Extension | What the player gets | Main keys (default) | Code | Design doc | State |
|---|---|---|---|---|---|
| **Villager overhaul (VOX)** | Professions, job sites, schedules, economy, happiness, levels, guards and patrols (combat rebuild: fight record, threat board, bows, walls), Cleric magic and summons, village life, hostile villages, village work and places (seats, muster, sick rest), new looks, villager sounds | `villager_overhaul` (on) / `villager-overhaul`; parts `vox_levels`, `vox_economy`, `vox_happiness`, `vox_guards`, `vox_patrols`, `vox_cleric_magic`, `vox_cleric_summon`, `vox_village_life`, `vox_hostile`, `vox_village_work` (all on); `vox_looks` (on); tuning in the server's `villagers.properties`; `sound_villager_*` sliders | `crates/mc-core/src/vox_ext/` (rules), `crates/mc-core/src/world/vox/`, `world/villagers.rs`, `world/vox_*.rs`; server `crates/mc-server/src/vox_net.rs`, `vox_patrol_net.rs`, `vox_config_file.rs`; client `vox_*.rs` (ledger, station, setup screens, looks); channel `MCRS|Vox`; save `data/mcrs_villages.dat` (VOX `VERSION` 7) | `docs/extensions/villagers/PLAN.md` (+ GUARDS-DESIGN, PLACES, TACTICS, THREATS, MOMENTS, CLERIC-SUMMON, BALANCE, COMBAT-BENCH, TEST-PLAN, TEXTURES, LIVING-VILLAGE, ALPHA2, ALPHA5) | Landed in many slices up to 0.7.23. Open: places audit fixes, rest-heal (villagers heal at the bed), places P5 (optional). Bench: `remote.py test ... -k voxfight_bench_table` |
| **Dynamic mob difficulty (DMD)** | Mobs scale with play time / gear: detection and tracking, creeper lunge and blast, skeleton burst and aim with lead, parkour, pursuit; `/mobdifficulty` command | `mob_difficulty` (off) / `mob-difficulty`; parameters in `mob-difficulty.properties` | `crates/mc-core/src/dmd_ext/`, `world/dmd.rs`, `world/dmd_parkour.rs`, `world/dmd_pursuit.rs`; server `dmd_config_file.rs` | `docs/extensions/dynamic-mob-difficulty-design.md`, `-spec.md`, `-config.md`, `-playtest.md`; `dmd-ai-refresh/PLAN.md` | DMD-1..6 landed; AI/pathing refresh planned (DMD-AI) |
| **Enchanting rework (ENCH)** | New enchanting / anvil / repair rules (merge debt, growth penalties, offer levels), optional hints, Illumination enchantment | `enchanting_rework` (off) / `enchanting-rework`; `enchanting_hints` (off); `illumination_enchant` (on); `enchanting-rework.properties` | `crates/mc-core/src/ench_ext/`, `world/enchanting.rs`, `illum.rs`; server `ench_net.rs`, `ench_config_file.rs`; channel `MCRS|Ench` | `docs/extensions/enchanting-rework-design.md`, `-spec.md`, `-config.md`, `-playtest.md`; sim `tools/scripts/ench_sim.py` | ENCH-1..8 landed; ENCH-9 (export report) todo |
| **Mob caps and spawn light** | Configurable mob caps (split surface / underground, separate caps in the Deep); hostile spawning by block light only | `mob_cap_*`, `mob_cap_split_monsters` (off), `deep_mob_cap` (on), `monster_spawn_max_light` (7 = vanilla) | `World.mob_caps` (`MobCaps::VANILLA`), `crates/mc-core/src/world/spawner.rs`, `mc-server/src/settings.rs` | `docs/extensions/mob-caps-and-spawn-light.md` | landed |
| **Ragdolls** | Server-simulated physics ragdolls (Rapier 0.36, deterministic): the ragdoll key makes the player collapse; mob deaths can ragdoll | `ragdoll_physics` (on) / `ragdoll-physics`; `ragdoll_mob_death_odds` (10000) | `crates/mc-server/src/ragdoll/`, client `crates/client/src/ragdoll/`, hooks in mc-core; channel `MCRS|Ragdoll` (v2); COMPAT 50 | `docs/extensions/ragdoll/PLAN.md` | v2 landed (012c20730). Open: audit M1/M2 running, S1-S8 todo, R6 (high fall into water) unreproduced |
| **Deep rules** | In the Deep (below y 0 in tall worlds): hunting mobs, no portals | `deep_hunt` (on), `deep_no_portals` (on) | `world/deep_hunt.rs`, `World::set_deep_rules` | worldgen docs (below) | landed |
| **Modern commands** | `/summon`, `/locate`, `/setblock`, `/fill`, `/clone`; names instead of ids in `/give`, `/effect`, `/enchant` | `modern_commands` (on) / `modern-commands` | `crates/mc-core/src/world/summon.rs`, `locate.rs`; `crates/mc-server/src/commands/` (`EXTENSION_COMMANDS`) | `docs/extensions/commands.md` | landed |
| **Spectator mode** | Game mode 3 like modern Minecraft | `spectator_mode` (on) / `spectator-mode` | `world/spectator.rs`, `mc-server/src/spectator.rs`; channel `MCRS|Spec` | `docs/extensions/spectator.md` | landed |
| **Breakable bedrock** | Bedrock breakable by TNT (rules in `bedrock-tnt.properties`) | `breakable_bedrock` (on) / `breakable-bedrock` | `crates/mc-core/src/bedrock_ext/`, `world/bedrock_tnt.rs`, `mc-server/src/bedrock_config_file.rs` | decision notes (grep `bedrock` in `docs/decisions/`) | landed |
| **Sonar block** | A craftable block that pings and shows dark spawnable pockets through the ground | `sonar_block` (off, FileOnly) / `sonar-block` | `crates/mc-core/src/sonar/`, `sonar.rs`, `mc-server/src/sonar.rs`; channel `MCRS|Sonar`; block 240 | `docs/extensions/spawn-sonar/PLAN.md` | SN-1/2 landed; hidden until SN-3 (client view) is built |
| **Small rules** | Fix traveller position, dry Nether / End, sleep announcements, modern trapdoors, snow golem damage, enderman griefing switch, stats per world / survival only, chat achievements | `fix_traveller_position`, `dry_nether_end`, `announce_sleep`, `modern_trapdoors` (on); `snow_golem_damage` (1); `enderman_griefing` (on = vanilla); `stats_per_world`, `stats_survival_only` (on); `announce_achievements` (off) | grep the key | QUEUE history (`grep -n KEY docs/history/queue-*.md`) | landed |
| **Server-side lossless / perf rules** | Simulation distance, ticking limited to view, dormant mobs, crowd push cap, server relight, threaded net I/O, server hardening (packet caps) | `simulation_distance` (7), `tick_limit_to_view`, `dormant_mobs`, `crowd_push_cap`, `server_relight`, `network_io_threads`, `server_hardening` (on) | `world/dormant.rs`, `World::set_mob_perf`, `world/relight_ext.rs`, `mc-server/src/netio/`, `hardening.rs` | `docs/SERVER_PERF.md`, `docs/extensions/perf/SERVER-PLAN-3.md` | landed |
| **Pause When Empty** | A dedicated server with nobody on saves the world and stops ticking until the next login; it still answers the server list, the first login resumes at once, console lines that need no world (`list`, `say`, `save-all`, `stop`, `op`, `ban` ...) run without waking it. The log says `[pause] paused: ...` / `[pause] resumed: ...`; the Server Manager shows "Paused (no players)". Measured on an empty server: 4.7 s to 0.03 s of CPU per 5 minutes, 930 to 3 wakeups a second | server `pause-when-empty-seconds` (300 = on, 0 = off; Server page, restart; dedicated only, no single-player switch because the integrated server always has its local player) | `mc-server/src/pause_empty.rs`, `bin/mc_serve.rs`; `mc_host::Console::paused`; the agent's idle loops | `docs/extensions/server-pause/ANSWERS.md`, `docs/decisions/pending/server-pause.md` | landed (2026-11-27) |

## 3. Backports (modern features in 1.6.4)

One master switch `backports` (on) plus about 45 `bp_*` switches (all on by default), grouped Fixes, Building, Gameplay,
New Blocks: e.g. stained glass, observers, stonecutter, wither rose, packed ice, coarse dirt, modern boats, modern
fishing with enchants, leads, baby zombies, arrow momentum, sponge, jukebox automation, floor buttons, cart stacking,
modern F3 (`bp_modern_f3`), more statistics, beacon tint and tall beam. Ids: blocks 200-231, items 2300-2399; client flag
bits over `MCRS|Ext` (u32, bits 0-26 used). Modern textures and sounds come from the owner's own modern jars through
`tools/scripts/backport_assets.py` and only individual files go into personal builds.

Code: `crates/mc-backports` (feature list, ids, stamp `mcrs/backports.json`, asset manifest), `crates/mc-core/src/bp_ext/`
and `world/bp_*.rs`, client `backport.rs`, `backport_blocks.rs`. Docs: `docs/extensions/backports/PLAN.md`, `ASSETS.md`,
`bp3-creative-info.md`. Detail: [crates/media-and-content.md](crates/media-and-content.md). State: landed (switches are
mostly launcher / world settings).

## 4. Multiplayer, media and content

| Extension | What | Main keys (default) | Code | Design doc | State |
|---|---|---|---|---|---|
| **Voice chat** | Proximity voice: Opus over UDP beside the game port, push-to-talk or activation, distance model, groups (normal / isolated / password), whisper, icons, mic test, denoise, AGC | client `voice_*` (`voice_enabled` on, `voice_mode` ptt, `voice_range` 48, `voice_groups` on ...); server `voice-enabled` (false), `voice-port` (0) | `crates/mc-voice`, `mc-server/src/voice_net.rs`, client `voice/`; `MCRS|Voice` | `docs/extensions/voice/PLAN.md` | V1-V4 landed, V5 partial (Server Manager router help), V6 not started |
| **Custom Art** | Easel paintings (upload an image, pick a size, downsample) and Disc Lathe music discs (upload a sound file), files hosted by the server, managed in game and in the Manager | `ca_enabled` (on); server limits `ca_*` (uploads everyone, 100 paintings, 20 discs, 2048 MB total ...) | `crates/art-image`, `crates/disc-audio`, `mc-core/src/custom_art/`, `mc-server/src/art_*.rs`, `easel_net.rs`, `disc_net.rs`, client `custom_painting*`, `custom_disc.rs`, `my_art*.rs`; `MCRS|Art`; world `custom_art/` | `docs/extensions/custom-art/PLAN.md`, `MANAGE-PLAN.md` | landed (COMPAT 12/15 era); `ca_show` / `ca_cache_mb` client rows of the plan not built (cache is a 512 MB constant) |
| **Content packs** | `.mcsp` packs (entities, structures, atmosphere ...) per world in `<world>/content/`, a library in `<game dir>/packs/`, sent to clients on join | `content_packs` (on) | `crates/mc-content`, `mc-server/src/content_net.rs`, client `content_*.rs`; `MCRS|Content` | `docs/extensions/studio/CONTENT.md` (`worldgen/PACKS.md` is the `.mcwg` format) | landed (foundation) |
| **Skin sharing** | Players' skins shared through the server | `share_skins`, `share_skin` (on) | `mc-server/src/skin_share.rs`, client `skins.rs`; `MCRS|Skin` | (grep `skin` in `docs/decisions/`) | landed |
| **Client updates from servers** | A newer server offers its signed client update before join; download over the game port | `update_from_servers` (on), `update_auto` (off); server `serve-client-updates` (true) | `crates/mc-update`, client `server_update.rs`, `server-manager/src/client_update.rs` | `docs/extensions/server-updates.md` | landed |
| **Fallbacks** | Every new block / item / mob has a vanilla stand-in for older clients and rolled-back worlds | always on (part of the protocol) | `crates/mc-core/src/fallback.rs`, `mc-server/src/fallback_sub.rs`; `MCRS|Ids` | `docs/extensions/fallbacks/SPEC.md`, `USER-NOTE.md` | landed (F1-F6) |
| **World stamp** | Warn before opening a world saved by a newer build | `world_newer_warning` (on); server `refuse-newer-world` (false) | `mc-server/src/world_stamp.rs`, `mc_update::build_stamp` | - | landed |
| **Smooth entities, instant travel** | Network smoothing of entity motion; no "Downloading terrain" screen on dimension change; death screen in portals | `entity_net_smooth`, `instant_travel`, `portal_death_screen` (on) | `world/net_smooth.rs`, client `instant_travel.rs`, `portal_death.rs` | - | landed |

## 5. Interface and quality of life (client)

| Extension | Keys (default) | Code (`crates/client/src/`) | Doc | State |
|---|---|---|---|---|
| Inventory sorting (R sort, V deposit, quick stack / restock, remembered chests, layout editor) | `inv_sort` (off), `inv_sort_*`; server assist `sort_assist` (on) | `inv_sort/`, `inv_sort_screen.rs`, `inv_sort_pickers.rs`; mc-core `inv_sort/`; server `sort_net.rs`; `MCRS|Sort` | `docs/extensions/inventory-sorting-design.md`, `inventory-sorting/groups.csv` | landed |
| Mouse tweaks (collect, shift-drag, wheel) | `mouse_tweaks` (on), `mt_*` | `mouse_tweaks.rs` | `docs/extensions/mousetweaks/PLAN.md` | MT-1/2 landed; T4 not built |
| Zoom (key, amount, easing, scroll) | `zoom_key` (on), `zoom_*` | `zoom.rs` | QUEUE history | landed |
| Orbit / third-person camera | `orbit_cam` (on), `orbit_*` | `orbit_cam.rs` | - | landed |
| HUD opacity and idle fade, FPS overlay | `hud_opacity_*` (100), `hud_fade` (off), `fps_overlay` (off) | `hud_fade.rs`, `hud_scene.rs` | - | landed |
| Modern F3, F3 day counter, modern stats screen, Tab ping number, bed chat history | `bp_modern_f3`, `f3_day_counter`, `modern_stats_screen`, `tab_ping_number`, `bed_chat_history` (on) | `modern_f3.rs`, `modern_stats.rs` | - | landed |
| Light overlay (F9; deliberately different from the Sonar) | `light_overlay` (off), `light_overlay_*` | `light_overlay.rs` | - | landed |
| Controls: Ctrl sprint, survival pick block, command suggestions, shift-craft into grid | `ctrl_sprint` (off), `survival_pick_block`, `command_suggestions`, `craft_shift_into_grid` (on) | `ctrl_sprint.rs`, `pick_block.rs`, `chat_suggest.rs` | - | landed |
| Mouse-button bindings: every key binding (movement, sneak, sprint, zoom, push-to-talk, attack / use / pick, sort / deposit in containers, hi-res screenshot) can be bound to any mouse button 0-15 on the Controls screen (shown "Button N"); a press on a screen is the screen's; vanilla container keys (drop, hotbar numbers) stay keyboard-only | no setting (the code is the 1.6.4 rule `button - 100`) | `mouse_bind.rs`, `main.rs` (`App::game_key`) | `docs/decisions/pending/keybind-mouse.md` | landed (2026-11-27) |
| Hi-res screenshots | `screenshot_scale` (2) | `hires_shot.rs` | - | landed |
| Option hints | `option_hints` (off) | settings screens | `docs/extensions/settings-ui/PLAN.md` | landed |
| Sound sliders per category (the voice slider is labelled "Voice Volume", the sky option "Sky Path"; priority sound effects such as explosions and thunder are capped at 28 at once), villager sound sliders, directional music | `sound_*` (100), `sound_villager_doors` (25), `directional_music` (off) | `sound_mixer.rs` and sound files | `docs/SOUNDS.md` | landed |
| The settings UI itself (few long pages, category rows, description beside each control, cost tags) | - | `settings_screens.rs`, `settings_model.rs`, `settings_layout.rs` | `docs/extensions/settings-ui/PLAN.md` | landed |

## 6. Graphics (client, Vulkan unless noted)

All look-changing rows default off; the GL renderer keeps the vanilla picture.

| Family | Keys (default) | Code | Doc | State |
|---|---|---|---|---|
| Renderer choice | `renderer` (vulkan; GL fallback), `vk_tier` (auto from the GPU bench), `gpu_bench_screen` | `gfx_options.rs`, `vk_backend.rs`, `gpu_bench*.rs`, render-vk `caps.rs` | `docs/CLIENT_PERF_VULKAN.md`, `docs/extensions/perf/GPU-MICROBENCH-PLAN.md` | landed |
| Render distance to 80, entity distance | `render_distance` (2..80), `render_distance_gl` (2..16), `entity_distance` (100 %) | `rd_state.rs`, `render_world.rs` | - | landed |
| Texture quality: mipmaps, anisotropic, anti-aliasing (FXAA / SMAA / MSAA / TAAU), render scale and upscalers | `mipmap_levels` (0), `anisotropic` (off), `antialiasing` (off), `render_scale` (100), `upscaler` (bilinear), `non_native_rendering` (off) | `mip_options.rs`, `aa_options.rs`, `render_scale.rs`, render-vk | - | landed |
| Connected textures (one switch, everything connects, pack CTM rules) | `connected_textures` (on) | `ctm.rs`, `ctm_pack*.rs` | memory rule "CTM one switch" | landed |
| Biome blend, skin transparency, item model fix, slab shading fix, fishing-rod fix, watertight seams | `biome_blend` (1 = vanilla 3x3), `skin_transparency` (off), `item_model_fix` (on), `slab_shading_fix` (off), `rod_fix` (on with Vulkan), `vk_watertight_seams` (on) | `biome_blend.rs`, `skin_alpha.rs`, `item_model_fix.rs`, `rod_fix.rs` | - | landed |
| Dynamic lights | `dynamic_lights` (off / fast / fancy), `dynamic_lights_strength` (50) | `dyn_lights.rs` | - | landed |
| Fog (presets, curve editor, scale, depth fog) | `fog_mode` (vanilla), `fog_start`, `fog_scale`, `fog_curve`, `depth_fog` (100 = vanilla) | `fog_options.rs`, `fog_curve_*.rs`, `depth_fog.rs` | - | landed |
| Sky and clouds (toggles, far clouds, cloud height) | `sky`, `stars`, `sun_moon` (on), `clouds_far` (off), `cloud_height` (128) | `sky.rs`, `clouds_far.rs` | - | landed |
| Details (shadows, weather opacity, clear glass water, beacon beam, name tags, Deep view) | `entity_shadows`, `clear_glass_water`, `deep_view` (on), `weather_opacity` (100) | various | - | landed |
| **Biome atmosphere** (per-biome particles, volumetric fog, light shafts) from a world's profiles made in World Studio | `biome_atmosphere` (off), `atmos_particles`, `atmos_fog` (auto), `light_shafts` (off) | `atmos_client/`, `shafts.rs`, render-vk `parts/atmos.wgsl`; mc-core `atmos_world.rs`; packs | `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md`, `ATM-IMPL.md`, `VOLUMETRICS-RESEARCH.md` | ATM-1..7 landed; ATM-8 open (unverified: QUEUE is behind git) |
| **Shine** (emissive glow; coloured light and bloom planned) | `shine_emissive` (off), `shine_glow` (100) | `shine.rs`, render-vk terrain | `docs/extensions/shine/PLAN.md`, `IMPL.md` | slice 1 landed |
| **HDR** (HDR10 / scRGB output, emissive highlights, paper white, max nits, SDR gamma, calibration screen) | `hdr` (off), `hdr_paper_white` (200), `hdr_max_nits` (0 = auto), `hdr_gamma` (2.2), `hdr_calibrate` | `hdr.rs`, `hdr_screen.rs`, render-vk | `docs/extensions/hdr/PLAN.md` | landed (0.7.23); needs the owner's HDR-screen test |
| **Distant terrain (LOD)** | `lod` (off), `lod_distance` (80), `lod_quality`, `lod_fog` (far), `lod_haze` (off), `lod_ring` (off), `lod_plants` (on), `lod_fade_band` (10), `lod_seed` (on), `lod_seed_threads`, `lod_seed_populate` (on), `lod_cache_mb` (2048); multiplayer `lod_share_worldgen` (on); server `max-lod-render-distance` (0), `lod-server-cache` (false) | `crates/mc-lod`, client `lod_*.rs`, render-vk `lod.wgsl`, `mc-server/src/lod_service.rs`, `mc-core/src/lod_seed*`; `MCRS|Lod`, `MCRS|Gen` | `docs/extensions/lod/` (PLAN, V2-PLAN, PT22-PLAN, LOD-TECH-HARDENED ...) | Big, ongoing. [crates/lod.md](crates/lod.md) |
| LOD water and ice | Water and ice sprites are drawn as world tiles (tiled once per block at every level, never stretched over a voxel); far water (voxels of 8 blocks and up, the column levels) uses a still copy of the sprite, near LOD keeps the animation; ice keeps its surface in the coarse mips | part of `lod` (no key; no format change) | `mc-lod` `lod_tables.rs` (`FLAG_WORLD_TILE`), `lod_vox.rs`, render-vk `lod.wgsl` | `docs/decisions/pending/lod-pt22-water.md`, `docs/extensions/lod/PT22-PLAN.md` | landed (PT22 slice 4, after 0.7.23) |
| Far chunks (a ring of real chunks past the view distance) | `far_chunks` (on), server `far-upload-limit` (8) | `mc-server/src/far_ring.rs`, `MCRS|Far` | - | landed |

## 7. Performance (lossless: same picture, faster)

Main page: `perf_layer` (on), `chunk_audit`, `fill_order` (vanilla), `chunk_send_rate`, `fps_limit`, `background_fps`,
`cull_leaves` (off: changes the look), `fog_cull` (exact), particle amounts (`particle_amount_*`, 100 = vanilla),
`rain_radius` (fancy), diagnostics (`flight_recorder` on, `flight_seconds` 30, `client_relight` off, `relaunch_after_gpu_reset` on: after a lost Vulkan device the game saves and restarts in the same world or server, 3 losses in 10 minutes make that one run use OpenGL; label "Relaunch on GPU Reset"; `docs/decisions/pending/render-fix-bd.md`).

**Robustness without a setting** (behaviour changes only when something fails; added by the 2026-11-27 audits): the Vulkan renderer retries a failed swapchain and a lost surface forever with backoff, picks a device that has the baseline capabilities, trims idle ring buffers, and caps LOD arena growth at 90 % of the VRAM budget (`VK_EXT_memory_budget`; the modern F3 shows `VRAM: used/budget MB`); a Vulkan start that crashed the driver leaves a `vk-init.guard` marker and the next starts use OpenGL until the build or the driver changes; hi-res screenshots check free memory; failed region / player file writes are retried and a corrupt player file is kept as `NAME.dat.corrupt`; Duplicate and backup refuse when the disk is too small; mesh-ahead state is dropped at a dimension change (a Nether death used to panic the mesh workers). Details: `render-fix-acf.md`, `render-fix-e.md`, `install-fix-c.md`, `save-fix-d.md`, `dims-panic.md`.

**Advanced Performance** (everything that keeps the picture identical; user 2026-11-09 moved them off the main page):
chunk loading (`local_chunks_raw`, `toroidal_window`, `chunk_prep_thread`, `mesh_inline_cap`, `chunk_apply_cap`),
culling (`occlusion_culling`, `particle_culling`, `region_cull`, `cull_faces`, `entity_graph_cull`, `section_graph`,
`gpu_culling`, `vk_gpu_occlusion`, `be_cheap_culling`), frame pacing (`frame_limiter` smooth, `limiter_point`),
optimisations (`net_decode_thread`, `hud_cache`, `entity_parallel` (off: slower at 360 mobs because of the emulator
thread), `draw_lists`, `vk_pipeline_cache`, `lazy_animation`), Vulkan optimisations (`vk_gpu_translucent`,
`vk_opaque_front_to_back`, `vk_solid_split`, `vk_vertex_palette`, `entity_indirect`, `emu_thread`,
`vk_native_model_walk`, `vk_gpu_pose`, `vk_dry_entities_sink`, `vk_cached_clouds`, `vk_sky_after_opaque`,
`vk_early_alpha`) and the render paths (`*_path` native / emulated, for debugging). Almost all default on.

Each lossless option is proved by a picture gate (`MC_GFX_DIFF=<key>:...` and a `*_diff.py` script: byte-identical frames
with the option on and off) and measured with a bench (GPU ms on weak iGPUs, CPU ms; `*_bench.py`). The rule
"don't land what isn't good": experiments that measured slower or gained nothing stay shelved on their branch. Plans and
results: `docs/extensions/perf/ROADMAP.md`, `CLIENT-PLAN-2.md`, `CLIENT-PLAN-3.md`, `GPU-PLAN.md`, `docs/PERF.md`,
`docs/CLIENT_PERF_VULKAN.md`, `docs/research/SODIUM_PLAN.md`, `docs/perf/STRESS-HISTORY.md`.

## 8. World generation and World Studio

| Extension | Keys (default) | Code | Doc | State |
|---|---|---|---|---|
| Custom world generation (configs, presets, biome rarity and size, shaping toolkit, ores across Y, caves builder, custom trees, structures / ruins, decoration, spawns, colours) | `world_gen` (off); server `worldgen-preset` (vanilla), `worldgen-height` (vanilla); per-world `worldgen/` folder | `crates/mc-worldgen-config`, `mc-core/src/worldgen_ext.rs`, `overworld*`, `custom_feature.rs`, `tree_custom.rs`, `mc-server/src/worldgen_admin.rs`, `gen_net.rs` | `docs/extensions/worldgen/PLAN.md`, `QUICKSTART.md`, `PACKS.md`, `PRESETS-2.md`, `PRESETS-3.md`, `CUSTOM-TREES.md`, `STRUCTURES-1.md`, `DESIGN-TOOLS.md`, `docs/extensions/wg-biome-size.md` | landed in many slices; presets-3 waiting for owner feedback |
| Chunk blending (new chunks blend with explored land) | part of world gen | `mc-core/src/blend.rs` | worldgen PLAN | landed |
| Tall and deep worlds (-128..512, bedrock kept, below-bedrock layer "the Deep", vertical biomes, protocol v2) | `worldgen-height`, `--upgrade-world` | `chunk_bands*.rs`, `band_*.rs`, `deep_gen.rs`, `mc-net/src/proto2.rs` | `HEIGHT_STATUS.md`, `HEIGHT_SITES.md` | landed |
| Beta 1.7.3 region preset | preset | `mc-core/src/beta/` | `BETA173.md` | landed (unverified detail) |
| World Studio (editor, seed map, 3D preview, packs `.mcwg`, live link, atmosphere, content pages) | - | `crates/world-studio` | `docs/extensions/studio/PLAN.md`, `FEATURE-BUILDER.md`, `LOOT.md` | landed; the "Studio as modding tool" plan continues |

Detail: [crates/worldgen-and-studio.md](crates/worldgen-and-studio.md).

## 9. Suite features (not game settings)

Installer and web setup, suite delta updates hosted by the Server Manager, the Server Manager itself (profiles, console,
properties and extension editors, groups, log times `server-log-times`), the remote Linux manager (agent, pairing,
remote files / backups / restore / Content tab; LAN-only by default with `install --allow-internet` and a Host-tab switch; Pause When Empty shown as "Paused (no players)"; hourly retry of a crashed server; New server on the Host tab). Docs: `docs/extensions/installer/PLAN.md`, `HOW-TO.md`,
`docs/extensions/server-manager/LOG-TIMES.md`, `docs/extensions/remote-manager/PLAN.md`, `ANSWERS.md`. Code and state:
[crates/launcher-installer-update.md](crates/launcher-installer-update.md),
[crates/hosting-and-remote.md](crates/hosting-and-remote.md).

## 10. Planned, not built

| Item | Doc | Note |
|---|---|---|
| Replay mod + editor app | `docs/extensions/replay/PLAN.md` | plan only |
| Sonar client view (SN-3) | `docs/extensions/spawn-sonar/PLAN.md` | the block exists, hidden |
| Shine coloured light + masked bloom, held / dropped item glow | `docs/extensions/shine/PLAN.md` | slices 2+ |
| DMD AI and pathing refresh | `docs/extensions/dmd-ai-refresh/PLAN.md` | plan |
| Server-hosted small LOD for iGPUs | `docs/extensions/lod/PLAN.md` | low priority |
| Mod loader and public mod API | `docs/modding/README.md`, `docs/PROJECT_BRIEF.md` phase 4 | the 1.0 milestone was "parity + the first mod system"; not started (unverified) |
| Enchanting export report (ENCH-9) | `docs/extensions/enchanting-rework-*.md` | todo |

## 11. Adding an extension end to end

1. **Decide with the owner.** Choices that change what the player sees go to the owner (the `/ask` skill: questionnaire
   rounds, recommendation first); record the answers in the extension's design doc `docs/extensions/<name>.md` (or a
   folder with `PLAN.md`). A big feature (3+ slices or a shared format) gets a plan first (<= 150 lines, slice list and
   the owner's questions; `docs/ref/WORKFLOW.md` "When an Opus plan is justified").
2. **Registry row** in `crates/mc-settings/src/registry.rs`: `tog(key, PageId, "Label", "default", Apply::Live |
   NextWorld | Restart)` (or `choice`, `slider`, `pct`, `bp`), then builders: `.hint("one sentence")`,
   `.at(UiPage, "Category")` (where it shows in the game's long pages), `.integrated("server-key")` for a server-side
   rule (single-player twin + `server.properties` key), `.dedicated()` for a server-only row, `.vk()` / `.gl()` for one
   renderer, `.cost(Cost::...)` for the GPU cost tag, `.env(&[...])` for old env names, `.needs(key)` / `.parent(key)` /
   `.part_of(key)` for dependent rows, `.ext()`, `.shown(Shown::FileOnly)` to hide it (builders in
   `crates/mc-settings/src/lib.rs` `impl Setting`). Labels must fit `BUTTON_TEXT_WIDTH` (148 GUI px). Run `python -I tools/scripts/gen_settings_doc.py` to
   regenerate `docs/ref/SETTINGS.md`. The registry's own tests check widths, page sizes (`MAX_CONTROLS`), defaults.
3. **Client side** (if any): add the key to `crates/client/src/ext_options.rs` (`KEYS`, the field, `get` / `set` arms)
   or `gfx_options.rs` for graphics; read it where the feature hooks in; apply live (`VkState::apply_options` for
   graphics; `Store::reload_if_changed` re-reads `rust-extensions.txt` when the launcher edits it). The launcher pages
   and the Server Manager editor pick the row up from the registry. Settings branches collide on key lists (KEYS
   length, page counts): land several of them through one integration branch (INTEG).
4. **Server / game rules**: read the key in `crates/mc-server/src/settings.rs` (`if p.contains(key)`, registry default
   otherwise, never written to the file) -> `HostConfig` / `Net` field -> `World` field or setter. In mc-core put pure
   rules in `crates/mc-core/src/<name>_ext/` and the world side in `world/<name>.rs`; the first line of every hook is the
   switch test; draw from your own `Random`, never the world's. Parameter file (`<name>.properties`) if the owner wants
   tunables (schema in `mc-settings/src/ext*.rs`, created only when the switch is on).
5. **Network**: a new `MCRS|<Name>` channel in `crates/mc-net/src/<name>_channel.rs` with a `VERSION` byte; the client
   registers it; the server sends only to registered peers; with the switch off nothing is sent.
6. **New ids**: a fallback row in `crates/mc-core/src/fallback.rs` in the same commit, then bump `COMPAT` in
   `crates/mc-update/src/lib.rs`. Saved data: a versioned format; older files must still load, newer ones are left alone.
7. **Tests**: the feature's own behaviour (unit tests beside the code, integration tests in `crates/<crate>/tests/`), and
   that off = vanilla (usually the existing golden tests prove it). Visual feature: screenshots (a `rustonly=1` scene or a
   `*_shots.py`), reviewed. Perf option: an A/B in GPU ms / CPU ms and a byte-identical picture gate.
8. **Decisions** in `docs/decisions/pending/<slug>.md`; the owner-facing playtest checklist in `docs/playtest/` at build
   time.
9. **Check and land**: `python -I tools/scripts/preland.py --quick --vm auto` (`PRELAND OK`), one conventional commit
   (`feat(<area>): ...`), then the coordinator runs `land.py <branch>`. Before the next owner build, `land.py --full`
   catches regressions of all features landed since the last build. The `builder` agent primer
   (`.claude/agents/builder.md`) encodes this whole recipe.
