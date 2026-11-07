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
use mc_server::integrated::{Handle, IntegratedConfig, IntegratedServer, MemoryPipe};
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
    /// and the worlds in `shutdown()`; this waits for it.
    fn stop(mut self) {
        // (a connection that never got into the game says goodbye as it is dropped)
        drop(self.remote.take());
        self.pipe.close_client();
        self.pipe.request_stop();
        if let Some(h) = self.handle.take() {
            match h.join() {
                Ok(()) => eprintln!("[client] the integrated server stopped"),
                Err(e) => eprintln!("[client] the integrated server ended with an error: {e}"),
            }
        }
    }

    /// `LocalConnection.setPaused` (the game loop sets it when `Minecraft.paused` changes; a plain store every frame is the same).
    pub fn set_paused(&self, paused: bool) {
        self.pipe.set_paused(paused);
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

/// The server's settings for a world the client opens (`IntegratedServer.init` / `loadWorld`): the client's difficulty, animals on,
/// monsters unless peaceful, PvP and flight on, view distance 10 (`IntegratedPlayerManager`), the level's own game mode, the base spawn
/// radius 16 that spreads where a new player appears (`MinecraftServer.isSpawnProtected` is false: only the dedicated server protects
/// the spawn; see [`HostConfig::integrated`]). `MC_INTEGRATED_VIEW` (test runs and the launcher's "Server view distance"; not vanilla
/// below or above 10) sets the view distance (3..=15); `MC_SIMULATION_DISTANCE` (the launcher's "Simulation distance"; D1, an
/// extension) the radius of random ticks around the player, 1..=15, vanilla 7 (the spawner's radius is one more). Both are options of the
/// Extensions screens too (`ext_options`: the variable, else the game's file, else vanilla's number), read here when a world is opened.
fn host_config(
    ctx: &Ctx,
    dir: PathBuf,
    name: &str,
    level: &LevelData,
    enchanting_rework: Option<std::sync::Arc<mc_core::ench_ext::EnchConfig>>,
    mob_difficulty: Option<std::sync::Arc<mc_core::dmd_ext::DmdConfig>>,
    breakable_bedrock: Option<std::sync::Arc<mc_core::bedrock_ext::BedrockConfig>>,
) -> HostConfig {
    let ext = crate::ext_options::current();
    // (LIGHT-HELMET: the single-player server offers Illumination when the world opens; this process holds the switch)
    mc_core::illum::set_active(ext.illumination_enchant);
    // (CUSTOM-ART: the Easel and the Disc Lathe, recipes and creative entries)
    mc_core::custom_art::set_active(ext.ca_enabled);
    let view = ext.server_view_distance as i32;
    let simulation = ext.simulation_distance as i32;
    // VK-RD (an extension): with the Vulkan renderer's `render_distance` the server sends what is drawn, up to 32 chunks (vanilla's integrated
    // server stays at 10, and `MC_INTEGRATED_VIEW` at 15 at most)
    let (view, max_view) = match ctx.options.render_distance_chunks() {
        Some(rd) => (rd, mc_server::settings::EXTENDED_MAX_VIEW_DISTANCE),
        None => (view, mc_server::settings::VANILLA_MAX_VIEW_DISTANCE),
    };
    HostConfig {
        clock_seed: None,
        seed: level.seed,
        generate_structures: level.map_features,
        // (`ChunkMap::new` asserts 3..=32, 15 at most without the extension; the host clamps the simulation distance itself)
        view_distance: view.clamp(3, max_view),
        simulation_distance: simulation,
        announce_achievements: ext.announce_achievements,
        stats_survival_only: ext.stats_survival_only,
        fix_traveller_position: ext.fix_traveller_position,
        spectator_mode: ext.spectator_mode,
        modern_commands: ext.modern_commands,
        modern_trapdoors: ext.modern_trapdoors,
        backports: crate::backport::current(),
        enderman_griefing: true,
        snow_golem_damage: ext.snow_golem_damage as i32,
        mob_perf: mc_core::world::MobPerf::OFF,
        deep_rules: mc_core::world::DeepRules::OFF,
        enchanting_rework,
        mob_difficulty,
        breakable_bedrock,
        worldgen: ext.world_gen.then(|| "vanilla".to_string()),
        worldgen_bounds: None,
        content_packs: ext.content_packs,
        ..HostConfig::integrated(dir, name, level.game_type, ctx.options.difficulty, ctx.game_dir.clone())
    }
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
        let mut cfg = IntegratedConfig::new(host_config(ctx, dir, &name, &level, enchanting_rework, mob_difficulty, breakable_bedrock), &owner);
        // (the extension `chunk-send-rate`: the integrated server's `Net` is set while the world opens)
        let setting = crate::ext_options::current().chunk_send_rate as i32;
        let raw_chunks = crate::ext_options::current().local_chunks_raw;
        let (chunk_send_rate, chunk_send_auto) = (mc_server::chunk_send_rate_for(setting), mc_server::chunk_send_auto_for(setting));
        // (SRV-RD, Far Chunks: past the server's view distance the render distance is filled from the save, at most 32 chunks out; one reader thread)
        let far_max = if crate::ext_options::current().far_chunks { crate::gfx_options::RENDER_DISTANCE_RANGE.1 } else { 0 };
        // (VOICE: a LAN world runs the voice relay when Open to LAN happens, only if both `voice_enabled` and `voice_lan` are on; the dedicated defaults apply)
        let voice_lan = {
            let s = crate::voice::Settings::current();
            let lan = crate::settings_store::with(|st| st.effective("voice_lan", &|name| std::env::var(name).ok())).is_some_and(|w| w == "on");
            s.enabled && lan
        };
        cfg.setup = Some(Box::new(move |net, _| {
            net.voice_cfg = mc_server::voice_net::VoiceConfig { enabled: voice_lan, ..Default::default() };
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
        self.stop_integrated();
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
            i.stop();
            // (a world that did not start leaves the statistics of its record too)
            if let Some(c) = self.ctx.as_ref() {
                c.stats.borrow_mut().store.leave();
                crate::inv_sort::store::set_scope(None);
            }
        }
    }

    /// The server thread's answer to "Open to LAN": the chat line (`Text.translatable("commands.publish.started", port)`, or the literal
    /// "commands.publish.failed"), and the game stops pausing once it is published.
    pub(crate) fn poll_publish(&mut self) {
        let (Some(i), Some(ctx)) = (self.integrated.as_mut(), self.ctx.as_mut()) else { return };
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
