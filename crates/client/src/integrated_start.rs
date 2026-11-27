//! Single-player through the integrated server (`Minecraft.startGame`, `setWorld(null)`, `isGamePaused`), behind `--integrated DIR`.
//!
//! `startGame` makes the `IntegratedServer` and starts its "Server thread" ([`IntegratedServer::spawn`]), shows `menu.loadingLevel`
//! with the server's loading stage while it opens the world (`while (!server.isLoading())`), then makes the `ClientNetworkHandler`
//! on the local connection ([`Remote::local`]); the login packet arrives through the pipe and the game goes on as a server game
//! (`App::join_remote`: `DownloadingTerrainScreen` until the first position). The pause is `Minecraft.paused`'s: a pausing screen
//! over this game tells the server thread through the pipe. Leaving (`GameMenuScreen`'s button, a lost connection, the window
//! closing) ends the connection with the quit packet, stops the server and waits for its thread (vanilla does not wait; the saved
//! state is the same and no second start can race the first one's save).

use crate::connect::{client_settings, DisconnectedScreen};
use crate::game::LoadingScreen;
use crate::net_client::Remote;
use crate::screen::{Action, MessageScreen};
use crate::{worlds, App, Ctx};
use mc_core::level::LevelData;
use mc_server::host::HostConfig;
use mc_server::integrated::{Handle, IntegratedConfig, IntegratedServer, MemoryPipe, StopWait};
use std::path::PathBuf;
use std::sync::mpsc;
use winit::event_loop::ActiveEventLoop;

/// `Minecraft.server` and the client's end of its connection, until the login arrives (then the game owns the [`Remote`]).
pub struct Integrated {
    handle: Option<Handle>,
    pipe: MemoryPipe,
    remote: Option<Box<Remote>>,
    /// The login packet was handled: the game is on the connection.
    pub joined: bool,
    /// "Open to LAN" was asked for and the server has not answered yet.
    publish_pending: bool,
    /// The world's folder (LOD L2 reads the save's region files from it).
    pub save_dir: PathBuf,
}

impl Integrated {
    /// `Minecraft.setWorld(null)`'s `server.stop()` (`running = false`), after the connection ended: the server thread saves the players
    /// and the worlds in `shutdown()`; this waits for it, for at most the stop limit ([`mc_server::crash_watch::stop_limit`], the watchdog's
    /// own, plus a grace). `Err(reason)`: the thread did not end (a tick that never ends, a save that never ends); it is left running, and
    /// nothing may open the world again in this process.
    fn stop(mut self) -> Result<(), String> {
        // (a connection that never got into the game says goodbye as it is dropped)
        drop(self.remote.take());
        crate::exit_save::clear();
        self.pipe.close_client();
        self.pipe.request_stop();
        let Some(h) = self.handle.take() else { return Ok(()) };
        eprintln!("[client] saving the world and stopping the integrated server");
        let limit = mc_server::crash_watch::stop_limit() + std::time::Duration::from_secs(15);
        match h.wait_stopped(limit, || {}) {
            StopWait::Stopped(Ok(())) => eprintln!("[client] the integrated server stopped"),
            StopWait::Stopped(Err(e)) => eprintln!("[client] the integrated server ended with an error: {e}"),
            StopWait::Hung(why) => return Err(why),
        }
        Ok(())
    }

    /// `LocalConnection.setPaused` (the game loop sets it when `Minecraft.paused` changes; a plain store every frame is the same).
    pub fn set_paused(&self, paused: bool) {
        self.pipe.set_paused(paused);
    }

    /// Render Distance or Server View changed while the world runs: the server's chunk map adds or removes the ring at its next tick (a plain store
    /// every frame is the same, the server acts on a change only).
    pub fn set_view_distance(&self, chunks: i32) {
        self.pipe.set_view_distance(chunks);
    }

    /// Chunks Per Tick and Raw Local Chunks changed while the world runs (SETTINGS-AUDIT: both are live): the server thread takes them at its next tick.
    pub fn set_tuning(&self, tuning: mc_server::integrated::Tuning) {
        self.pipe.set_tuning(tuning);
    }

    /// `IntegratedServer.publish(mode, allowCommands)` (the Open to LAN screen's button): the server thread opens the listener on its next
    /// pass, [`App::poll_publish`] shows its answer.
    pub fn publish(&mut self, game_mode: i32, allow_commands: bool) {
        self.publish_pending = true;
        self.pipe.publish(game_mode, allow_commands);
    }

    /// `IntegratedServer.isPublished()`.
    pub fn is_published(&self) -> bool {
        self.pipe.is_published()
    }
}

/// The crash text when Save and Quit (or leaving, or closing the window) could not stop the server thread.
pub(crate) fn hung_stop_message(why: &str) -> String {
    format!("Save and Quit could not finish: {why}. The game ends now; the world keeps its last save (see crash-reports for the server's state).")
}

/// The view distance the integrated server runs with: single player is capped like a dedicated server (user 2026-11-16). The Server View option is
/// the cap (default 20) on the chunks the world loads and sends; a Render Distance below it is all that is needed (what is not drawn is not sent).
/// Render Distance above the cap is drawn from saved chunks by the far ring ([`sp_far_max`]) and by Distant Terrain. Always 3..=80, which is what
/// `ChunkMap::new` asserts. Called again while the world runs ([`Integrated::set_view_distance`]): both numbers are live.
pub(crate) fn sp_view_distance(server_view: i32, render_distance: i32) -> i32 {
    server_view.min(render_distance).clamp(3, mc_server::settings::MAX_VIEW_DISTANCE)
}

/// The far ring of a single-player world (`max-lod-render-distance`, automatic: 80 with Far Chunks on, none without).
pub(crate) fn sp_far_max(far_chunks: bool) -> i32 {
    if far_chunks {
        mc_server::settings::MAX_LOD_RENDER_DISTANCE
    } else {
        0
    }
}

/// The transport options to ask of a running world now: Chunks Per Tick (`chunk_send_rate`) and Raw Local Chunks (`local_chunks_raw`) as the options say.
/// Read every frame like [`wanted_view_now`], so it is cheap.
pub(crate) fn wanted_tuning_now() -> mc_server::integrated::Tuning {
    let o = crate::ext_options::current();
    let setting = o.chunk_send_rate as i32;
    mc_server::integrated::Tuning { chunk_send_rate: mc_server::chunk_send_rate_for(setting), chunk_send_auto: mc_server::chunk_send_auto_for(setting), raw_chunks: o.local_chunks_raw }
}

/// SETTINGS-AUDIT: the single-player rows of the dedicated server's `voice-*` and `ca-*` keys (those named `prefix`...), as the server's own properties, so
/// the server reads them with the code of its file (the same clamps and words). `word` answers the stored word of a key (`None`: the default); a word the
/// row does not accept is the default; a toggle's `on` / `off` is `true` / `false` there.
pub(crate) fn sp_server_props(prefix: &str, word: &dyn Fn(&str) -> Option<String>) -> mc_server::properties::ServerProperties {
    let mut p = mc_server::properties::ServerProperties::in_memory();
    for s in mc_settings::SETTINGS.iter().filter(|s| s.key.starts_with(prefix)) {
        let mc_settings::Side::Integrated { server_key } = s.side else { continue };
        let w = word(s.key).filter(|w| s.accepts(w)).or_else(|| s.default_value(false, true).map(str::to_string)).unwrap_or_default();
        let w = match (s.control, w.as_str()) {
            (mc_settings::Control::Toggle, "on") => "true".to_string(),
            (mc_settings::Control::Toggle, "off") => "false".to_string(),
            _ => w,
        };
        p.set(server_key, w);
    }
    p
}

/// The art store's limits of a single-player world (the `ca_*` rows).
pub(crate) fn sp_art_config(word: &dyn Fn(&str) -> Option<String>) -> mc_server::art_net::ArtConfig {
    mc_server::settings::art_config(&mut sp_server_props("ca_", word))
}

/// The voice relay of a world opened to LAN (the `voice_range` ... rows; `enabled` is Voice Chat and Voice on LAN together).
pub(crate) fn sp_voice_config(word: &dyn Fn(&str) -> Option<String>, enabled: bool) -> mc_server::voice_net::VoiceConfig {
    mc_server::voice_net::VoiceConfig { enabled, ..mc_server::settings::voice_config(&mut sp_server_props("voice_", word)) }
}

/// The word of a key in the settings store as the game reads it.
fn store_word(key: &str) -> Option<String> {
    crate::settings_store::with(|st| st.effective(key, &|name| std::env::var(name).ok()))
}

/// The view distance to ask of a running world now: Server View against the Render Distance as the options say. Read every frame, so it is cheap.
pub(crate) fn wanted_view_now(options: &crate::options::GameOptions) -> i32 {
    sp_view_distance(crate::ext_options::current().server_view_distance as i32, options.render_distance_value())
}

/// The server's settings for a world the client opens (`IntegratedServer.init` / `loadWorld`): the client's difficulty, animals on,
/// monsters unless peaceful, PvP and flight on, view distance 10 (`IntegratedPlayerManager`), the level's own game mode, the base spawn
/// radius 16 that spreads where a new player appears (`MinecraftServer.isSpawnProtected` is false: only the dedicated server protects
/// the spawn; see [`HostConfig::integrated`]). `MC_INTEGRATED_VIEW` (test runs and the launcher's "Server view distance"; not vanilla
/// below or above 10) sets the view distance (3..=15); `MC_SIMULATION_DISTANCE` (the launcher's "Simulation distance"; D1, an
/// extension) the radius of random ticks around the player, 1..=15, vanilla 7 (the spawner's radius is one more). Both are options of the
/// Extensions screens too (`ext_options`: the variable, else the game's file, else vanilla's number), read here when a world is opened.
#[allow(clippy::too_many_arguments)]
fn host_config(
    ctx: &Ctx,
    dir: PathBuf,
    name: &str,
    level: &LevelData,
    enchanting_rework: Option<std::sync::Arc<mc_core::ench_ext::EnchConfig>>,
    mob_difficulty: Option<std::sync::Arc<mc_core::dmd_ext::DmdConfig>>,
    breakable_bedrock: Option<std::sync::Arc<mc_core::bedrock_ext::BedrockConfig>>,
    villagers: Option<std::sync::Arc<mc_core::vox_ext::VoxConfig>>,
) -> HostConfig {
    let ext = crate::ext_options::current();
    // (the next-world options as they stand are applied by this world: the options screen's "Applies to the next world" line starts over)
    crate::settings_screens::world_applied();
    // (LIGHT-HELMET: the single-player server offers Illumination when the world opens; this process holds the switch)
    mc_core::illum::set_active(ext.illumination_enchant);
    // (CUSTOM-ART: the Easel and the Disc Lathe, recipes and creative entries)
    mc_core::custom_art::set_active(ext.ca_enabled);
    // (SPAWN-SONAR: the Sonar block, recipe, creative entry and the ping)
    mc_core::sonar::set_active(ext.sonar);
    let view = ext.server_view_distance as i32;
    let simulation = ext.simulation_distance as i32;
    // single player is capped like a dedicated server: the Server View option, never more than the Render Distance (live: `Integrated::set_view_distance`)
    let view = sp_view_distance(view, ctx.options.render_distance_value());
    let cfg = HostConfig {
        clock_seed: None,
        seed: level.seed,
        generate_structures: level.map_features,
        // (`ChunkMap::new` asserts 3..=32, 15 at most without the extension; the host clamps the simulation distance itself)
        view_distance: view,
        simulation_distance: simulation,
        announce_achievements: ext.announce_achievements,
        world_stamp: ext.world_newer_warning,
        stats_survival_only: ext.stats_survival_only,
        entity_net_smooth: ext.entity_net_smooth,
        fix_traveller_position: ext.fix_traveller_position,
        dry_nether_end: ext.dry_nether_end,
        announce_sleep: ext.announce_sleep,
        spectator_mode: ext.spectator_mode,
        ragdoll_physics: ext.ragdoll_physics,
        ragdoll_mob_death_odds: ext.ragdoll_mob_death_odds,
        modern_commands: ext.modern_commands,
        modern_trapdoors: ext.modern_trapdoors,
        // (Shift-Click to Grid is the player's own choice: the single-player server always serves the button, the client asks or not)
        craft_shift_grid: true,
        sort_assist: ext.sort_assist,
        backports: crate::backport::current(),
        snow_golem_damage: ext.snow_golem_damage as i32,
        enchanting_rework,
        mob_difficulty,
        breakable_bedrock,
        villagers,
        worldgen: ext.world_gen.then(|| "vanilla".to_string()),
        worldgen_bounds: None,
        content_packs: ext.content_packs,
        ..HostConfig::integrated(dir, name, level.game_type, ctx.options.difficulty, ctx.game_dir.clone())
    };
    with_server_rules(cfg, &ext)
}

/// SP-SERVER-ROWS: the rules the dedicated server reads from `server.properties` (the registry's Mobs, Mob Caps and World Rules rows), taken by the
/// single-player server from the client's options when the world opens. With every row at its default this is the dedicated server's default.
/// A row off (or at vanilla's number) is the vanilla core: [`mc_core::world::MobPerf::OFF`], [`mc_core::world::DeepRules::OFF`], the caps of
/// [`mc_core::world::MobCaps::VANILLA`] (the Deep's own cap acts only in a world that has a Deep), light 7, endermen griefing, no server relight.
pub(crate) fn with_server_rules(mut cfg: HostConfig, ext: &crate::ext_options::ExtOptions) -> HostConfig {
    cfg.enderman_griefing = ext.enderman_griefing;
    cfg.tick_limit_to_view = ext.tick_limit_to_view;
    cfg.drop_unloaded_ticks = ext.drop_unloaded_ticks;
    cfg.monster_spawn_block_light_limit = ext.monster_spawn_max_light as i32;
    cfg.server_relight = ext.server_relight;
    cfg.mob_perf = mc_core::world::MobPerf { dormant: ext.dormant_mobs, push_cap: ext.crowd_push_cap };
    cfg.deep_rules = mc_core::world::DeepRules { hunt: ext.deep_hunt, no_portals: ext.deep_no_portals };
    cfg.mob_caps = mc_core::world::MobCaps {
        monster: ext.mob_cap_monsters as i32,
        creature: ext.mob_cap_animals as i32,
        ambient: ext.mob_cap_ambient as i32,
        water: ext.mob_cap_water as i32,
        split_monsters: ext.mob_cap_split_monsters,
        monster_surface: ext.mob_cap_monsters_surface as i32,
        monster_underground: ext.mob_cap_monsters_underground as i32,
        deep_cap: ext.deep_mob_cap,
        deep_monster: ext.mob_cap_deep_monsters as i32,
        deep_creature: ext.mob_cap_deep_animals as i32,
        deep_ambient: ext.mob_cap_deep_ambient as i32,
        deep_water: ext.mob_cap_deep_water as i32,
    };
    cfg
}

/// The lines of stdin on a thread (`MC_STDIN_CHAT`).
pub fn stdin_lines() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("stdin-chat".into()).spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        loop {
            line.clear();
            match stdin.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let l = line.trim();
                    if !l.is_empty() && tx.send(l.to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

impl App {
    /// `Minecraft.startGame(saveName, name, settings)` for the world in `dir`: the server thread starts, the loading screen shows
    /// until [`App::poll_integrated`] sees it ready.
    pub(crate) fn start_integrated(&mut self, dir: PathBuf, name: String, event_loop: &ActiveEventLoop) {
        let ctx = self.ctx.as_mut().unwrap();
        let Some(level) = worlds::read_level_dir(&dir) else {
            let screen = MessageScreen::new(&ctx.lang.translate("selectWorld.title"), &[&format!("{}: level.dat could not be read.", dir.display())]);
            self.handle(Action::Open(Box::new(screen)), event_loop);
            return;
        };
        // the extension `enchanting-rework` (ENCH-1): the parameters are `<game dir>/enchanting-rework.properties` (written on first use);
        // an invalid value refuses to open the world, with its line
        let enchanting_rework = if crate::ext_options::current().enchanting_rework {
            match mc_server::ench_config_file::load_or_create(&ctx.game_dir.join(mc_server::ench_config_file::FILE_NAME)) {
                Ok(loaded) => {
                    for n in &loaded.notes {
                        eprintln!("[client] {n}");
                    }
                    Some(std::sync::Arc::new(loaded.config))
                }
                Err(errs) => {
                    let lines: Vec<&str> = errs.iter().map(String::as_str).collect();
                    let screen = MessageScreen::new(&ctx.lang.translate("selectWorld.title"), &lines);
                    self.handle(Action::Open(Box::new(screen)), event_loop);
                    return;
                }
            }
        } else {
            None
        };
        // the extension `mob-difficulty` (DMD-1): the parameters are `<game dir>/mob-difficulty.properties` (written on first use); an invalid
        // value refuses to open the world, with its line (the switch off never creates the file)
        let mob_difficulty = if crate::ext_options::current().mob_difficulty {
            match mc_server::dmd_config_file::load_or_create(&ctx.game_dir.join(mc_server::dmd_config_file::FILE_NAME)) {
                Ok(loaded) => {
                    for n in &loaded.notes {
                        eprintln!("[client] {n}");
                    }
                    Some(std::sync::Arc::new(loaded.config))
                }
                Err(errs) => {
                    let lines: Vec<&str> = errs.iter().map(String::as_str).collect();
                    let screen = MessageScreen::new(&ctx.lang.translate("selectWorld.title"), &lines);
                    self.handle(Action::Open(Box::new(screen)), event_loop);
                    return;
                }
            }
        } else {
            None
        };
        // the extension `breakable-bedrock` (BEDROCK-TNT): `<game dir>/bedrock-tnt.properties`, as for mob-difficulty
        let breakable_bedrock = if crate::ext_options::current().breakable_bedrock {
            match mc_server::bedrock_config_file::load_or_create(&ctx.game_dir.join(mc_server::bedrock_config_file::FILE_NAME)) {
                Ok(loaded) => {
                    for n in &loaded.notes {
                        eprintln!("[client] {n}");
                    }
                    Some(std::sync::Arc::new(loaded.config))
                }
                Err(errs) => {
                    let lines: Vec<&str> = errs.iter().map(String::as_str).collect();
                    let screen = MessageScreen::new(&ctx.lang.translate("selectWorld.title"), &lines);
                    self.handle(Action::Open(Box::new(screen)), event_loop);
                    return;
                }
            }
        } else {
            None
        };
        // the extension `villager-overhaul` (VOX): `<game dir>/villagers.properties`, as for mob-difficulty; the part switches are the options'
        let villagers = if crate::ext_options::current().villager_overhaul {
            match mc_server::vox_config_file::load_or_create(&ctx.game_dir.join(mc_server::vox_config_file::FILE_NAME)) {
                Ok(loaded) => {
                    for n in &loaded.notes {
                        eprintln!("[client] {n}");
                    }
                    let o = crate::ext_options::current();
                    let mut config = loaded.config;
                    config.parts = mc_core::vox_ext::VoxParts { levels: o.vox_levels, economy: o.vox_economy, happiness: o.vox_happiness, guards: o.vox_guards, patrols: o.vox_patrols, cleric_magic: o.vox_cleric_magic, summon: o.vox_cleric_summon, village_life: o.vox_village_life, hostile: o.vox_hostile, work: o.vox_village_work };
                    Some(std::sync::Arc::new(config))
                }
                Err(errs) => {
                    let lines: Vec<&str> = errs.iter().map(String::as_str).collect();
                    let screen = MessageScreen::new(&ctx.lang.translate("selectWorld.title"), &lines);
                    self.handle(Action::Open(Box::new(screen)), event_loop);
                    return;
                }
            }
        } else {
            None
        };
        let owner = ctx.local.name.clone();
        let save_dir = dir.clone();
        {
            // `startGame`: the world's own record (the extension), and `stats.increment(Stats.GAMES_STARTED, 1)`
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut st = ctx.stats.borrow_mut();
            st.store.enter(&mc_core::stats_store::world_scope(&folder));
            crate::inv_sort::store::set_scope(Some(&mc_core::stats_store::world_scope(&folder)));
            st.increment(mc_core::stats::GAMES_STARTED, 1);
        }
        // (the owner, cheats and the other single-player rules are `IntegratedServer::open`'s: `integrated::apply_rules`)
        let mut cfg = IntegratedConfig::new(host_config(ctx, dir, &name, &level, enchanting_rework, mob_difficulty, breakable_bedrock, villagers), &owner);
        // (the extension `chunk-send-rate`: the integrated server's `Net` is set while the world opens)
        let setting = crate::ext_options::current().chunk_send_rate as i32;
        let raw_chunks = crate::ext_options::current().local_chunks_raw;
        let (chunk_send_rate, chunk_send_auto) = (mc_server::chunk_send_rate_for(setting), mc_server::chunk_send_auto_for(setting));
        // (SRV-RD, Far Chunks: past the server's view distance the render distance is filled from the save, up to 80 chunks out: the single-player
        // server gets `max-lod-render-distance` 80 by itself; one reader thread)
        let far_max = sp_far_max(crate::ext_options::current().far_chunks);
        // (VOICE: a LAN world runs the voice relay when Open to LAN happens, only if both `voice_enabled` and `voice_lan` are on; the dedicated defaults apply)
        let voice_lan = {
            let s = crate::voice::Settings::current();
            let lan = crate::settings_store::with(|st| st.effective("voice_lan", &|name| std::env::var(name).ok())).is_some_and(|w| w == "on");
            s.enabled && lan
        };
        let hardening = crate::ext_options::current().server_hardening;
        let io_threads = crate::ext_options::current().network_io_threads;
        // (SETTINGS-AUDIT: the relay's range, bitrate cap and groups are the player's own rows; the art store's limits and the world rules of the players who join too)
        let voice_cfg = sp_voice_config(&store_word, voice_lan);
        mc_server::art_net::set_config(sp_art_config(&store_word));
        let on = |key: &str| store_word(key).is_none_or(|w| w != "off");
        let (share_skins, lod_share_worldgen) = (on("share_skins"), on("lod_share_worldgen"));
        cfg.setup = Some(Box::new(move |net, _| {
            net.hardening = hardening;
            net.network_io_threads = io_threads;
            net.voice_cfg = voice_cfg;
            net.share_skins = share_skins;
            net.lod_share_worldgen = lod_share_worldgen;
            net.far_max = far_max;
            net.far_threads = 1;
            net.chunk_send_rate = chunk_send_rate;
            // (HZ-2: Auto follows the single player's own acks; no bytes cap in memory)
            net.chunk_send_auto = chunk_send_auto;
            // (HZ-4: the bulk chunk packets of the in-memory connection go uncompressed)
            net.memory_raw_chunks = raw_chunks;
        }));
        let title = ctx.lang.translate("menu.loadingLevel");
        eprintln!("[client] starting the integrated server");
        let handle = IntegratedServer::spawn(cfg);
        let pipe = handle.pipe.clone();
        // (SAVE-FIX F4: the failures of an earlier world are not this world's)
        mc_core::save_health::clear();
        crate::exit_save::register(&handle.pipe, &save_dir);
        self.integrated = Some(Integrated { handle: Some(handle), pipe, remote: None, joined: false, publish_pending: false, save_dir });
        self.clear_stack();
        self.stack.push(Box::new(LoadingScreen::new(title)));
        self.init_top();
    }

    /// The client thread's side of `startGame`'s loop and of the login: the loading stage on the screen while the server opens the
    /// world, then the connection to it, then the login packet.
    pub(crate) fn poll_integrated(&mut self, event_loop: &ActiveEventLoop) {
        let Some(i) = self.integrated.as_mut() else { return };
        if i.joined {
            return;
        }
        if i.remote.is_none() {
            if i.pipe.is_finished() {
                if let Some(message) = i.pipe.error().filter(|m| i.pipe.crashed() && !m.contains("not ported")) {
                    self.game_crashed(&message);
                }
                let reason = i.pipe.error().unwrap_or_else(|| "The integrated server ended before the game started.".into());
                self.stop_integrated();
                let screen = DisconnectedScreen::new("disconnect.lost", "disconnect.genericReason".into(), Some(vec![reason]));
                self.handle(Action::Replace(Box::new(screen)), event_loop);
                return;
            }
            let ready = i.pipe.is_ready();
            let stage = i.pipe.loading_stage();
            let ctx = self.ctx.as_ref().unwrap();
            let text = stage.map(|k| ctx.lang.translate(&k)).unwrap_or_default();
            if ready {
                let remote = Remote::local(i.pipe.clone(), &ctx.local.name, client_settings(ctx));
                i.remote = Some(Box::new(remote));
            }
            if let Some(l) = self.stack.last_mut() {
                l.set_status(&text);
            }
            return;
        }
        let mut remote = i.remote.take().expect("checked above");
        match remote.pump_login() {
            Ok(Some(info)) => {
                self.handle(Action::JoinRemote(remote, info), event_loop);
                // the same client tick goes on reading the queue (`LocalConnection.tick` handles everything that arrived): the first
                // position packet, sent right behind the login, closes the downloading screen before the frame ends - the screen would
                // pause the game (and the server) for the frames in between
                if let (Some(g), Some(ctx)) = (self.game.as_mut(), self.ctx.as_ref()) {
                    g.tick_remote_network(ctx);
                }
                self.poll_remote(event_loop);
            }
            Ok(None) => i.remote = Some(remote),
            Err(f) => {
                drop(remote);
                self.stop_integrated();
                let (title, reason, args) = f.screen();
                self.handle(Action::Replace(Box::new(DisconnectedScreen::new(title, reason, args))), event_loop);
            }
        }
    }

    /// `Minecraft.gameCrashed(report)` after `integratedServerCrashed`: the server thread threw (`MinecraftServer.run` already wrote its
    /// `crash-reports/crash-DATE-server.txt` and `shutdown()` saved the players and the worlds), the client's main loop sees `crashed`,
    /// prints the report, writes `crash-reports/crash-DATE-client.txt` in the game directory and ends the program (`System.exit(-1)`,
    /// `-2` when the report could not be saved). There is no way back to the title screen. A panic that says "not ported" is not this:
    /// it is a gap of this port and shows as a lost connection ([`crate::net_client::Failure::from_closed`]).
    pub(crate) fn game_crashed(&mut self, message: &str) -> ! {
        // (DEEP-TNT-FREEZE: a server thread that hangs - the watchdog's crash - cannot be joined; the program ends without it)
        if self.integrated.as_ref().is_none_or(|i| i.pipe.is_finished()) {
            self.stop_integrated();
        }
        mc_server::crash_watch::end_session(&self.game_dir, "client");
        let record = mc_server::crash::last_panic().filter(|r| r.message == message).unwrap_or(mc_server::crash::PanicRecord { message: message.to_string(), ..Default::default() });
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let text = mc_server::crash::crash_report_text(secs, "Exception in server tick loop", &record, -1);
        println!("{text}");
        let dir = self.game_dir.join("crash-reports");
        let file = dir.join(format!("crash-{}-client.txt", mc_server::crash::file_stamp(secs)));
        let code = match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, &text)) {
            Ok(()) => {
                println!("#@!@# Game crashed! Crash report saved to: #@!@# {}", file.display());
                -1
            }
            Err(_) => {
                println!("#@?@# Game crashed! Crash report could not be saved. #@?@#");
                -2
            }
        };
        std::process::exit(code)
    }

    /// `Minecraft.setWorld(null)` for the server: stops it and waits for its thread. The game (and with it the connection's quit packet)
    /// has to be gone first.
    pub(crate) fn stop_integrated(&mut self) {
        if let Some(i) = self.integrated.take() {
            let stopped = i.stop();
            // (a world that did not start leaves the statistics of its record too)
            if let Some(c) = self.ctx.as_ref() {
                c.stats.borrow_mut().store.leave();
                crate::inv_sort::store::set_scope(None);
            }
            // THREADS-AUDIT 1: a server thread that cannot end (the watchdog's hang report is written) is not waited for for ever; the
            // program ends as a crash of the server thread (what is already on disk stays; saving from here would race the hung thread)
            if let Err(why) = stopped {
                self.game_crashed(&hung_stop_message(&why));
            }
        }
    }

    /// The server thread's answer to "Open to LAN": the chat line (`Text.translatable("commands.publish.started", port)`, or the literal
    /// "commands.publish.failed"), and the game stops pausing once it is published.
    pub(crate) fn poll_publish(&mut self) {
        let (Some(i), Some(ctx)) = (self.integrated.as_mut(), self.ctx.as_mut()) else { return };
        // (SAVE-FIX F4: a save that keeps failing is shown in the chat, red, at once and then every minute)
        if let Some(line) = crate::save_warning::next_chat_line() {
            ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &format!("\u{a7}c{line}"));
        }
        // (a `/publish` typed in the chat publishes it as well)
        ctx.lan_published = i.is_published();
        if !i.publish_pending {
            return;
        }
        if let Some(port) = i.pipe.take_publish_result() {
            i.publish_pending = false;
            let text = crate::lan_screen::publish_message(ctx, port.as_deref());
            ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, &text);
        }
    }

    /// `MC_MENU_DO`: one scripted click on the menu screens per frame (before any game), for the harness.
    pub(crate) fn run_menu_script(&mut self, event_loop: &ActiveEventLoop) {
        if self.game.is_some() || self.menu_script.is_empty() {
            return;
        }
        let Some(step) = self.menu_script.pop_front() else { return };
        let (name, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
        // wait:N: N frames pass first (a player who clicks a moment after the title appeared)
        if name == "wait" {
            if let Ok(n) = arg.parse::<u32>() {
                if n > 0 {
                    self.menu_script.push_front(format!("wait:{}", n - 1));
                }
            }
            return;
        }
        // panic: the harness's crash (the crash report of the main thread's panic is written and the program ends)
        if name == "panic" {
            panic!("MC_MENU_DO panic step");
        }
        if name != "screen" {
            eprintln!("[client] unknown menu step {step}");
            return;
        }
        let (Some(ctx), Some(s)) = (self.ctx.as_mut(), self.stack.last_mut()) else {
            self.menu_script.push_front(step);
            return;
        };
        match s.script_screen(ctx, arg) {
            Some(a) => self.handle(a, event_loop),
            None => self.menu_script.push_front(step),
        }
    }

    /// `Minecraft.isSingleplayer()`: a game on the integrated server.
    pub(crate) fn integrated_running(&self) -> bool {
        self.integrated.as_ref().is_some_and(|i| i.joined)
    }

    /// The lines the harness typed on stdin (`MC_STDIN_CHAT`) are the player's chat.
    pub(crate) fn drain_stdin_chat(&mut self) {
        let (Some(rx), Some(ctx)) = (self.stdin_chat.as_ref(), self.ctx.as_ref()) else { return };
        while let Ok(line) = rx.try_recv() {
            eprintln!("[client] console: /{line}");
            ctx.chat.borrow_mut().outgoing.push(format!("/{line}"));
        }
    }
}

/// SP-SERVER-ROWS: the single-player rows reach the integrated server. Each test turns a row on and off in [`ExtOptions`], builds the server's
/// config the way `host_config` does ([`with_server_rules`] over [`HostConfig::integrated`]), opens the world as the integrated server does
/// ([`mc_server::host::Host::open_integrated`]) and reads what the overworld, the Nether and the End run with.
#[cfg(test)]
mod server_rules_tests {
    use super::*;
    use crate::ext_options::ExtOptions;
    use mc_core::world::{DeepRules, MobCaps, MobPerf};
    use mc_server::host::Host;

    fn config(dir: &std::path::Path, ext: &ExtOptions) -> HostConfig {
        with_server_rules(HostConfig::integrated(dir.join("world"), "sp-rules", 0, 2, dir.to_path_buf()), ext)
    }

    /// What the three worlds of an opened integrated server run with.
    #[derive(Debug, PartialEq)]
    struct Rules {
        perf: MobPerf,
        deep: DeepRules,
        caps: MobCaps,
        light: i32,
        enderman: bool,
        relight: bool,
    }

    fn rules_of(w: &mc_core::world::World) -> Rules {
        Rules { perf: w.mob_perf, deep: w.deep_rules, caps: w.mob_caps, light: w.monster_spawn_block_light_limit, enderman: w.enderman_griefing, relight: w.server_relight }
    }

    /// Opens a world with `ext`; the rules of the overworld, which must be the Nether's and the End's too.
    fn opened(ext: &ExtOptions) -> Rules {
        let tmp = tempfile::tempdir().expect("a temp dir");
        let mut host = Host::open_integrated(config(tmp.path(), ext), |_, _| {}).expect("the world opens");
        let over = rules_of(&host.server.world);
        assert_eq!(host.server.with_nether(|w| rules_of(w)), over, "the Nether runs the overworld's rules");
        assert_eq!(host.server.with_end(|w| rules_of(w)), over, "the End runs the overworld's rules");
        over
    }

    #[test]
    fn the_defaults_are_the_dedicated_servers_defaults() {
        let r = opened(&ExtOptions::default());
        assert_eq!(r.perf, MobPerf::ON);
        assert_eq!(r.deep, DeepRules::ON);
        assert_eq!(r.caps, MobCaps::VANILLA);
        assert_eq!((r.light, r.enderman, r.relight), (7, true, true)); // (LOD playtest 1115: the server relight is on)
    }

    #[test]
    fn the_dormant_mobs_switch_reaches_the_integrated_server() {
        let on = opened(&ExtOptions { dormant_mobs: true, ..ExtOptions::default() });
        let off = opened(&ExtOptions { dormant_mobs: false, ..ExtOptions::default() });
        assert_eq!(on.perf, MobPerf { dormant: true, push_cap: true });
        assert_eq!(off.perf, MobPerf { dormant: false, push_cap: true });
        // (nothing else moved)
        assert_eq!((on.deep, on.caps), (off.deep, off.caps));
    }

    #[test]
    fn the_crowd_push_cap_switch_reaches_the_integrated_server() {
        let on = opened(&ExtOptions { crowd_push_cap: true, ..ExtOptions::default() });
        let off = opened(&ExtOptions { crowd_push_cap: false, ..ExtOptions::default() });
        assert_eq!(on.perf, MobPerf { dormant: true, push_cap: true });
        assert_eq!(off.perf, MobPerf { dormant: true, push_cap: false });
        // (both off is the vanilla core)
        assert_eq!(opened(&ExtOptions { dormant_mobs: false, crowd_push_cap: false, ..ExtOptions::default() }).perf, MobPerf::OFF);
    }

    #[test]
    fn the_deep_hunt_switch_reaches_the_integrated_server() {
        let on = opened(&ExtOptions { deep_hunt: true, ..ExtOptions::default() });
        let off = opened(&ExtOptions { deep_hunt: false, ..ExtOptions::default() });
        assert_eq!(on.deep, DeepRules { hunt: true, no_portals: true });
        assert_eq!(off.deep, DeepRules { hunt: false, no_portals: true });
        assert_eq!(on.perf, off.perf);
    }

    #[test]
    fn the_deep_no_portals_switch_reaches_the_integrated_server() {
        let on = opened(&ExtOptions { deep_no_portals: true, ..ExtOptions::default() });
        let off = opened(&ExtOptions { deep_no_portals: false, ..ExtOptions::default() });
        assert_eq!(on.deep, DeepRules { hunt: true, no_portals: true });
        assert_eq!(off.deep, DeepRules { hunt: true, no_portals: false });
        // (both off is the vanilla core)
        assert_eq!(opened(&ExtOptions { deep_hunt: false, deep_no_portals: false, ..ExtOptions::default() }).deep, DeepRules::OFF);
    }

    /// The generic path: every other row (the mob caps, the Deep's caps, the spawn light, endermen, the server relight) is read by the same
    /// function from its field, and a changed value is what the three worlds run with.
    #[test]
    fn the_other_rows_reach_the_integrated_server() {
        let ext = ExtOptions {
            enderman_griefing: false,
            monster_spawn_max_light: 11,
            server_relight: true,
            mob_cap_monsters: 80,
            mob_cap_split_monsters: true,
            mob_cap_monsters_surface: 55,
            mob_cap_monsters_underground: 90,
            mob_cap_animals: 12,
            mob_cap_ambient: 20,
            mob_cap_water: 8,
            deep_mob_cap: false,
            mob_cap_deep_monsters: 60,
            mob_cap_deep_animals: 14,
            mob_cap_deep_ambient: 18,
            mob_cap_deep_water: 7,
            ..ExtOptions::default()
        };
        let r = opened(&ext);
        assert_eq!((r.light, r.enderman, r.relight), (11, false, true));
        assert_eq!(
            r.caps,
            MobCaps {
                monster: 80,
                creature: 12,
                ambient: 20,
                water: 8,
                split_monsters: true,
                monster_surface: 55,
                monster_underground: 90,
                deep_cap: false,
                deep_monster: 60,
                deep_creature: 14,
                deep_ambient: 18,
                deep_water: 7
            }
        );
        // (every row at vanilla's value is the vanilla core)
        let vanilla = ExtOptions { dormant_mobs: false, crowd_push_cap: false, deep_hunt: false, deep_no_portals: false, server_relight: false, ..ExtOptions::default() };
        let r = opened(&vanilla);
        assert_eq!((r.perf, r.deep, r.caps, r.light, r.enderman, r.relight), (MobPerf::OFF, DeepRules::OFF, MobCaps::VANILLA, 7, true, false));
    }

    /// Single player is capped like a dedicated server: Server View is the cap, Render Distance above it is the far ring's (80 chunks out, automatic).
    #[test]
    fn single_player_loads_server_view_and_the_far_ring_takes_the_rest() {
        // the default Server View 20 with Render Distance 80: the world loads 20 chunks, the far ring serves 20..80
        let (view, far) = (sp_view_distance(20, 80), sp_far_max(true));
        assert_eq!((view, far), (20, 80));
        assert!(far > view, "a far ring exists: the client's render distance 80 is past the view of {view}");
        // a Render Distance under the cap is all that is loaded; the cap and the range limits
        assert_eq!((sp_view_distance(20, 8), sp_view_distance(20, 20), sp_view_distance(30, 80), sp_view_distance(99, 99), sp_view_distance(1, 80), sp_view_distance(20, 2)), (8, 20, 30, 80, 3, 3));
        // Far Chunks off: no ring
        assert_eq!(sp_far_max(false), 0);
        // the defaults of the options: Server View 20
        assert_eq!(ExtOptions::default().server_view_distance, 20);
    }

    /// The registry's slider and the options agree on 3..=80; the removed `extended_view_distance` key is no setting any more.
    #[test]
    fn the_server_view_slider_reaches_80_and_the_extended_switch_is_gone() {
        assert!(mc_settings::setting("extended_view_distance").is_none());
        assert_eq!(ExtOptions::default().get("extended_view_distance"), None);
        assert_eq!(crate::ext_options::SERVER_VIEW_DISTANCE_RANGE, (3, 80));
        // a Host opens with 80 chunks (no assert in `ChunkMap::new`)
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = config(dir.path(), &ExtOptions::default());
        cfg.view_distance = sp_view_distance(80, 80);
        let mut host = Host::open_integrated(cfg, |_, _| {}).expect("the world opens");
        assert_eq!(host.server.with_net(|net, _| net.chunk_map.view_distance), 80);
    }

    /// The rows are the registry's: the client key, the server key of the dedicated server's file, the default the dedicated server has.
    #[test]
    fn every_row_is_a_single_player_row_with_the_dedicated_servers_key_and_default() {
        let d = ExtOptions::default();
        for (key, server_key, default) in [
            ("dormant_mobs", "dormant-mobs", "on"),
            ("crowd_push_cap", "crowd-push-cap", "on"),
            ("deep_hunt", "deep-hunt", "on"),
            ("deep_no_portals", "deep-no-portals", "on"),
            ("enderman_griefing", "enderman-griefing", "on"),
            ("tick_limit_to_view", "tick-limit-to-view", "on"),
            ("drop_unloaded_ticks", "drop-unloaded-ticks", "on"),
            ("monster_spawn_max_light", "monster-spawn-max-light", "7"),
            ("mob_cap_monsters", "mob-cap-monsters", "70"),
            ("mob_cap_split_monsters", "mob-cap-split-monsters", "off"),
            ("mob_cap_monsters_surface", "mob-cap-monsters-surface", "70"),
            ("mob_cap_monsters_underground", "mob-cap-monsters-underground", "70"),
            ("mob_cap_animals", "mob-cap-animals", "10"),
            ("mob_cap_ambient", "mob-cap-ambient", "15"),
            ("mob_cap_water", "mob-cap-water", "5"),
            ("deep_mob_cap", "deep-mob-cap", "on"),
            ("mob_cap_deep_monsters", "mob-cap-deep-monsters", "70"),
            ("mob_cap_deep_animals", "mob-cap-deep-animals", "10"),
            ("mob_cap_deep_ambient", "mob-cap-deep-ambient", "15"),
            ("mob_cap_deep_water", "mob-cap-deep-water", "5"),
            ("server_relight", "server-relight", "on"),
            ("server_hardening", "server-hardening", "on"),
            ("network_io_threads", "network-io-threads", "on"),
        ] {
            let row = mc_settings::setting(key).unwrap_or_else(|| panic!("{key} has no registry row"));
            assert_eq!(row.side, mc_settings::Side::Integrated { server_key }, "{key}");
            assert_eq!(row.default_value(false, true), Some(default), "{key}");
            assert_eq!(d.get(key).as_deref(), Some(default), "{key}");
            assert_eq!(row.apply, mc_settings::Apply::NextWorld, "{key}");
        }
    }
}

#[cfg(test)]
mod stop_tests {
    #[test]
    fn the_hung_stop_message_says_what_happened() {
        let m = super::hung_stop_message("the server thread did not end within 135 s of the stop");
        assert!(m.contains("Save and Quit could not finish") && m.contains("135 s") && m.contains("last save"), "{m}");
    }
}

/// SETTINGS-AUDIT: the `voice_*` and `ca_*` rows of single player reach the LAN relay and the art store through the server's own readers, and with every row
/// at its default they are the dedicated server's defaults.
#[cfg(test)]
mod sp_audit_rows_tests {
    use super::*;
    use mc_server::art_net::{ArtConfig, Uploads};
    use mc_server::voice_net::VoiceConfig;

    fn none(_: &str) -> Option<String> {
        None
    }

    fn words<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn every_row_at_its_default_is_the_dedicated_servers_default() {
        assert_eq!(sp_voice_config(&none, false), VoiceConfig::default());
        assert_eq!(sp_voice_config(&none, true), VoiceConfig { enabled: true, ..VoiceConfig::default() });
        assert_eq!(sp_art_config(&none), ArtConfig::default());
        // (the dedicated server's reader of an empty file says the same)
        let mut empty = mc_server::properties::ServerProperties::in_memory();
        assert_eq!(mc_server::settings::art_config(&mut empty), ArtConfig::default());
        assert_eq!(mc_server::settings::voice_config(&mut empty), VoiceConfig::default());
    }

    #[test]
    fn a_changed_voice_row_reaches_the_lan_relay_and_is_clamped_like_the_servers_file() {
        let w = words(&[("voice_range", "20"), ("voice_shout_range", "100"), ("voice_max_bitrate", "24"), ("voice_groups", "off"), ("voice_group_cross_dimension", "on")]);
        let c = sp_voice_config(&w, true);
        assert_eq!((c.enabled, c.range, c.shout_range, c.max_bitrate_kbps, c.groups, c.group_cross_dimension), (true, 20, 100, 24, false, true));
        // a word the row does not accept is the default (never a panic, never a silent zero)
        let bad = words(&[("voice_range", "loud"), ("voice_max_bitrate", "-5"), ("voice_groups", "maybe")]);
        assert_eq!(sp_voice_config(&bad, false), VoiceConfig::default());
        // the player's Voice Chat / Voice on LAN decide `enabled`, the rows never do
        assert!(!sp_voice_config(&w, false).enabled);
    }

    #[test]
    fn a_changed_art_row_reaches_the_art_store_config() {
        let w = words(&[
            ("ca_uploads", "ops"),
            ("ca_max_paintings", "40"),
            ("ca_paintings_mb", "64"),
            ("ca_max_discs", "5"),
            ("ca_discs_mb", "256"),
            ("ca_total_mb", "512"),
            ("ca_ops_unlimited", "off"),
            ("ca_trash_days", "0"),
            ("ca_rate_kbps", "1024"),
            ("ca_max_px", "32"),
            ("ca_max_disc_secs", "120"),
            ("ca_fetch_timeout", "0"),
            ("ca_fallback_painting", "vanilla"),
            ("ca_fallback_disc", "cat"),
        ]);
        let c = sp_art_config(&w);
        assert_eq!(c.uploads, Uploads::Ops);
        assert_eq!((c.max_paintings, c.painting_quota_bytes, c.max_discs, c.disc_quota_bytes, c.total_bytes), (40, 64 << 20, 5, 256 << 20, 512 << 20));
        assert_eq!((c.ops_unlimited, c.trash_days, c.rate_kbps, c.max_px, c.max_disc_secs, c.fetch_timeout_secs), (false, 0, 1024, 32, 120, 0));
        assert_ne!(c.fallback_painting, ArtConfig::default().fallback_painting);
        assert_ne!(c.fallback_disc, ArtConfig::default().fallback_disc);
        // an unknown word is the default
        let bad = words(&[("ca_uploads", "somebody"), ("ca_max_px", "17"), ("ca_fallback_disc", "nope")]);
        assert_eq!(sp_art_config(&bad), ArtConfig::default());
    }

    #[test]
    fn the_live_tuning_follows_the_options() {
        let t = wanted_tuning_now();
        let o = crate::ext_options::current();
        assert_eq!(t.raw_chunks, o.local_chunks_raw);
        assert_eq!(t.chunk_send_rate, mc_server::chunk_send_rate_for(o.chunk_send_rate as i32));
    }
}
