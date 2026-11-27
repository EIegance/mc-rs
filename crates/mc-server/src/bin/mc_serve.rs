//! A server the original 1.6.4 client can join:
//! `mc_serve [--world DIR] [--host H] [--port P] [--seed N] [--view D] [--simulation-distance N] [--max N] [--motd TEXT] [--op NAME]... [--files DIR] [--jar FILE]`.
//! Offline accounts only (online-mode=false). The world lives in DIR (default `world-rs`): Anvil region files and
//! level.dat, loaded when present, saved every 900 ticks and on `save-all` / `stop` (typed on the console, which takes every
//! vanilla command: `op NAME`, `give`, `gamemode`, `time set day`, ...; operators also type them in chat, with a slash).
//! `ops.txt`, `white-list.txt`, `banned-players.txt` and `banned-ips.txt` live in `--files` (default the current folder);
//! `--jar` (a 1.6.4 client or server jar, found in `vendor-private/1.6.4` by default) gives the console English text.
//! `server.properties` in `--files` is read as `DedicatedServer.init()` reads it (see `mc_server::settings`): the options above
//! override it; a value this server cannot honour (`unsupported()`) stops the start with the line to change. Packets
//! whose handling is not ported are ignored; features that are not ported panic (the server stops, with the reason).


use mc_server::host::{Host, HostConfig};
use mc_server::netio::Listener;
use mc_server::properties::ServerProperties;
use mc_server::settings::{level_seed, unseeded_random_long, world_type_key, CommandLine, DedicatedSettings};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The world folder (and `LevelName`) when neither `--world` nor `level-name` says (vanilla: "world"; this server's folder is
/// gitignored under this name).
const DEFAULT_LEVEL_NAME: &str = "world-rs";

/// HZ-3: mimalloc (feature `mimalloc`, part of `perf-layer`): the allocator was 13-17 % of the server's profile. Nothing in the port
/// depends on allocation addresses (audited: the one pointer-as-integer key, `extra_carvers`' foreign-mask lookup, is only a lookup).
#[cfg(all(feature = "mimalloc", not(feature = "memstat")))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Slice M1: `--features memstat` counts the live heap bytes (`MC_MEMSTAT=1` prints them with the world's counters).
#[cfg(feature = "memstat")]
#[global_allocator]
static ALLOC: mc_core::memstat::CountingAlloc = mc_core::memstat::CountingAlloc;

fn main() {
    mc_core::compression::init_codec_from_env();
    mc_server::crash::install_panic_hook();
    // (PERF-FLIGHT-1104: a 1 ms timer period for the whole process, as Java runs; `MC_TIMER_1MS=0` keeps the default tick)
    let _timer_period = mc_server::win_timer::Period1ms::from_env();
    let mut seed_arg: Option<i64> = None;
    let mut port_arg: Option<u16> = None;
    let mut view_arg: Option<i32> = None;
    let mut simulation_arg: Option<i32> = None;
    let mut max_arg: Option<i32> = None;
    let mut spawn_protection_arg: Option<i32> = None;
    let mut motd_arg: Option<String> = None;
    let mut no_monsters = false;
    let mut host_arg: Option<String> = None;
    let mut world_arg: Option<PathBuf> = None;
    let mut files = PathBuf::from(".");
    let mut jar: Option<PathBuf> = None;
    let mut ops: Vec<String> = Vec::new();
    let mut allow_flight_arg = false;
    let mut managed = false;
    let mut upgrade_arg: Option<PathBuf> = None;
    let mut art_scan_arg: Option<PathBuf> = None;
    let mut upgrade_preset = String::from("vanilla");
    let mut upgrade_range: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("a value after the option");
        match a.as_str() {
            "--seed" => seed_arg = Some(v().parse().expect("a number")),
            "--port" => port_arg = Some(v().parse().expect("a port")),
            "--view" => view_arg = Some(v().parse().expect("a number")),
            "--simulation-distance" => simulation_arg = Some(v().parse().expect("a number")),
            "--max" => max_arg = Some(v().parse().expect("a number")),
            "--spawn-protection" => spawn_protection_arg = Some(v().parse().expect("a number")),
            "--motd" => motd_arg = Some(v()),
            "--no-monsters" => no_monsters = true,
            "--host" => host_arg = Some(v()),
            "--world" => world_arg = Some(PathBuf::from(v())),
            "--files" => files = PathBuf::from(v()),
            "--jar" => jar = Some(PathBuf::from(v())),
            "--op" => ops.push(v()),
            "--allow-flight" => allow_flight_arg = true,
            "--managed" => managed = true,
            // WG-UPG: `--upgrade-world <world folder> [--preset <id>] [--range tall|<min_y>:<max_y>]` upgrades a closed world to the deep &
            // tall range (backup first) and exits; the Server Manager runs it
            "--upgrade-world" => upgrade_arg = Some(PathBuf::from(v())),
            // ART-MANAGE M5: `--art-scan <world folder>` counts where each Custom Art file is used (writes custom_art/uses.json) and exits; the Server Manager runs it
            "--art-scan" => art_scan_arg = Some(PathBuf::from(v())),
            "--preset" => upgrade_preset = v(),
            "--range" => upgrade_range = Some(v()),
            other => panic!("unknown option {other}"),
        }
    }
    if let Some(dir) = art_scan_arg {
        std::process::exit(art_scan_command(&dir));
    }
    if let Some(dir) = upgrade_arg {
        std::process::exit(upgrade_world_command(&dir, &upgrade_preset, upgrade_range.as_deref()));
    }
    // server.properties in the --files dir (`ServerProperties`): read as `DedicatedServer.init()` reads it, a missing key written
    // back with its default. What the command line names is not read (vanilla: `-port`, `--world`).
    let mut props = ServerProperties::load(&files.join("server.properties")).unwrap_or_else(|e| {
        mc_server::slog!("{e}");
        std::process::exit(1);
    });
    let has_level = |d: &std::path::Path| d.join("level.dat").exists() || d.join("level.dat_old").exists();
    let s = DedicatedSettings::read(
        &mut props,
        CommandLine { port_given: port_arg.is_some(), world_given: world_arg.is_some() },
        DEFAULT_LEVEL_NAME,
        false,
        |name| has_level(&world_arg.clone().unwrap_or_else(|| PathBuf::from(name.unwrap_or(DEFAULT_LEVEL_NAME)))),
    );
    // LOG-TIMES: from here on every line is stamped (and copied to server.log) when `server-log-times` is on
    mc_server::serverlog::install(s.log_times, &files.join("server.log"));
    let unsupported = s.unsupported();
    if !unsupported.is_empty() {
        mc_server::slog!("server.properties asks for things this server does not have:");
        for u in &unsupported {
            mc_server::slog!("  {u}");
        }
        mc_server::slog!("Change those lines (or remove them) and start again.");
        std::process::exit(1);
    }
    if s.online_mode {
        mc_server::slog!("**** online-mode=true is not supported: mc_serve has offline accounts only (it never contacts the Mojang or Microsoft session servers).");
        mc_server::slog!("Set online-mode=false in server.properties and start again.");
        std::process::exit(1);
    }
    for n in s.notices() {
        mc_server::slog!("(note) {n}");
    }
    let port: u16 = port_arg.unwrap_or_else(|| {
        let p = s.server_port.unwrap_or(25565);
        u16::try_from(p).unwrap_or_else(|_| {
            mc_server::slog!("server-port={p} is not a port");
            std::process::exit(1);
        })
    });
    // (`--view` obeys the same limit as `view-distance`: 80)
    let view = view_arg.map_or(s.view_distance, mc_server::settings::clamp_view_distance);
    if let Some(v) = view_arg.filter(|v| *v != view) {
        mc_server::slog!("(note) --view {v} is above the {} this server allows: using {view}", mc_server::settings::MAX_VIEW_DISTANCE);
    }
    // the extension (D1): the flag, else `simulation-distance` of server.properties, else vanilla's 7
    let simulation = simulation_arg.or(s.simulation_distance).unwrap_or(mc_core::world::VANILLA_SIMULATION_DISTANCE);
    if !mc_core::world::SIMULATION_DISTANCE_RANGE.contains(&simulation) {
        mc_server::slog!("simulation-distance={simulation} is outside {:?}: using the nearest value", mc_core::world::SIMULATION_DISTANCE_RANGE);
    }
    if simulation != mc_core::world::VANILLA_SIMULATION_DISTANCE {
        mc_server::slog!("**** simulation-distance={simulation} is an extension (vanilla 1.6.4 ticks and spawns within 7 / 8 chunks of a player).");
    }
    // the extension `enchanting-rework` (ENCH-1): its parameter file sits next to server.properties, read only when the switch is on
    let enchanting_rework = s.enchanting_rework.then(|| {
        let loaded = mc_server::ench_config_file::load_or_create(&files.join(mc_server::ench_config_file::FILE_NAME)).unwrap_or_else(|errs| {
            for e in errs {
                mc_server::slog!("{e}");
            }
            mc_server::slog!("Fix those lines (or remove the file to get the defaults) and start again.");
            std::process::exit(1);
        });
        for n in &loaded.notes {
            mc_server::slog!("(note) {n}");
        }
        std::sync::Arc::new(loaded.config)
    });
    // the extension `mob-difficulty` (DMD-1): its parameter file sits next to server.properties, read only when the switch is on
    // (an off server never creates it)
    let mob_difficulty = s.mob_difficulty.then(|| {
        let loaded = mc_server::dmd_config_file::load_or_create(&files.join(mc_server::dmd_config_file::FILE_NAME)).unwrap_or_else(|errs| {
            for e in errs {
                mc_server::slog!("{e}");
            }
            mc_server::slog!("Fix those lines (or remove the file to get the defaults) and start again.");
            std::process::exit(1);
        });
        for n in &loaded.notes {
            mc_server::slog!("(note) {n}");
        }
        std::sync::Arc::new(loaded.config)
    });
    // the extension `illumination-enchant` (LIGHT-HELMET): the helmet enchantment Illumination is registered for this process (table, books, /enchant)
    mc_core::illum::set_active(s.illumination_enchant);
    // the extension `ca-enabled` (CUSTOM-ART): the Easel and the Disc Lathe (recipes) are offered in this process
    mc_core::custom_art::set_active(s.ca_enabled);
    // the extension `sonar-block` (SPAWN-SONAR): the Sonar block and its ping
    mc_core::sonar::set_active(s.sonar);
    mc_server::art_net::set_config(s.art.clone());
    // the extension `breakable-bedrock` (BEDROCK-TNT): its parameter file sits next to server.properties, read only when the switch is on
    let breakable_bedrock = s.breakable_bedrock.then(|| {
        let loaded = mc_server::bedrock_config_file::load_or_create(&files.join(mc_server::bedrock_config_file::FILE_NAME)).unwrap_or_else(|errs| {
            for e in errs {
                mc_server::slog!("{e}");
            }
            mc_server::slog!("Fix those lines (or remove the file to get the defaults) and start again.");
            std::process::exit(1);
        });
        for n in &loaded.notes {
            mc_server::slog!("(note) {n}");
        }
        std::sync::Arc::new(loaded.config)
    });
    // the extension `villager-overhaul` (VOX): its parameter file sits next to server.properties, read only when the master switch is on
    let villagers = s.villager_overhaul.then(|| {
        let loaded = mc_server::vox_config_file::load_or_create(&files.join(mc_server::vox_config_file::FILE_NAME)).unwrap_or_else(|errs| {
            for e in errs {
                mc_server::slog!("{e}");
            }
            mc_server::slog!("Fix those lines (or remove the file to get the defaults) and start again.");
            std::process::exit(1);
        });
        for n in &loaded.notes {
            mc_server::slog!("(note) {n}");
        }
        let mut config = loaded.config;
        config.parts = s.vox_parts;
        std::sync::Arc::new(config)
    });
    let max = max_arg.unwrap_or(s.max_players);
    let spawn_protection = spawn_protection_arg.unwrap_or(s.spawn_protection);
    let motd = motd_arg.unwrap_or_else(|| s.motd.clone());
    let monsters = !no_monsters && s.spawn_monsters;
    // loopback by default (no firewall prompt; vanilla listens on every address); --host 0.0.0.0 or server-ip for LAN players
    let bind_ip = host_arg.unwrap_or_else(|| if s.server_ip.is_empty() { "127.0.0.1".to_string() } else { s.server_ip.clone() });
    let allow_flight = allow_flight_arg || s.allow_flight;
    let level_name = s.level_name.clone().unwrap_or_default();
    let dir = world_arg.clone().unwrap_or_else(|| PathBuf::from(&level_name));
    // `loadWorld(saveName, name, ...)`: the world's name is the folder name given, else `level-name`
    let world_name = match &world_arg {
        Some(w) => w.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        None => level_name,
    };
    // `new Random().nextLong()` for an empty (or 0) `level-seed`; a number; else the string's hashCode
    let seed = seed_arg.unwrap_or_else(|| {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1);
        level_seed(&s.level_seed, || unseeded_random_long(nanos))
    });
    let type_key = world_type_key(&s.level_type);
    let save_name = world_name.clone();
    // WG-F5 for servers: `worldgen-preset` may name a pack in `<server folder>/packs/` (or a path); an unknown name is logged and the default is used
    let (new_world_preset, preset_error) = if s.worldgen {
        mc_core::worldgen_ext::server_new_world_preset(&s.worldgen_preset, &files)
    } else {
        (s.worldgen_preset.clone(), None)
    };
    if let Some(e) = preset_error {
        mc_server::slog!("(worldgen) {e}");
    }
    // WORLD-STAMP: a world saved by a newer build is warned about (and refused only with `refuse-newer-world`); never a backup
    match mc_server::world_stamp::server_start_gate(&dir, s.world_newer_warning, s.refuse_newer_world) {
        Ok(Some(line)) => eprintln!("[WARNING] {line}"),
        Ok(None) => {}
        Err(line) => {
            eprintln!("[SEVERE] {line}");
            std::process::exit(1);
        }
    }
    let cfg = HostConfig {
        clock_seed: None,
        dir: dir.clone(),
        world_name,
        seed,
        level_type: type_key.to_string(),
        generate_structures: s.generate_structures,
        generator_settings: s.generator_settings.clone(),
        game_mode: s.game_mode_id(),
        difficulty: s.difficulty,
        monsters,
        spawn_animals: s.spawn_animals,
        pvp: s.pvp,
        view_distance: view,
        simulation_distance: simulation,
        monster_spawn_block_light_limit: s.monster_spawn_block_light_limit,
        mob_caps: s.mob_caps,
        server_relight: s.server_relight,
        modern_trapdoors: s.modern_trapdoors,
        craft_shift_grid: s.craft_shift_grid,
        sort_assist: s.sort_assist,
        backports: s.backports,
        enderman_griefing: s.enderman_griefing,
        tick_limit_to_view: s.tick_limit_to_view,
        drop_unloaded_ticks: s.drop_unloaded_ticks,
        snow_golem_damage: s.snow_golem_damage,
        mob_perf: s.mob_perf,
        deep_rules: s.deep_rules,
        announce_achievements: s.announce_achievements,
        world_stamp: s.world_newer_warning,
        stats_survival_only: s.stats_survival_only,
        entity_net_smooth: s.entity_net_smooth,
        fix_traveller_position: s.fix_traveller_position,
        dry_nether_end: s.dry_nether_end,
        announce_sleep: s.announce_sleep,
        spectator_mode: s.spectator_mode,
        ragdoll_physics: s.ragdoll_physics,
        ragdoll_mob_death_odds: s.ragdoll_mob_death_odds,
        modern_commands: s.modern_commands,
        enchanting_rework,
        mob_difficulty,
        breakable_bedrock,
        villagers,
        worldgen: s.worldgen.then_some(new_world_preset),
        worldgen_bounds: (s.worldgen_height == "tall").then_some(mc_worldgen_config::WorldBounds::TALL),
        content_packs: s.content_packs,
        max_players: max,
        spawn_protection,
        allow_flight,
        spawn_npcs: s.spawn_npcs,
        allow_nether: s.allow_nether,
        hardcore: s.hardcore.unwrap_or(false),
        files: files.clone(),
    };
    // the commands: the operators / ban lists / white list files, the level's default game mode, the English text of the console
    // (vanilla `DedicatedServer.startServer` binds the port before `loadAllWorlds`: a second server on a busy port must not open the world, whose
    // `session.lock` it would take from the running one)
    let listener = Listener::bind_with(&bind_ip, port, &motd, mc_server::netio::IoMode::for_setting(s.network_io_threads)).unwrap_or_else(|e| {
        mc_server::slog!("**** FAILED TO BIND TO PORT!");
        mc_server::slog!("The exception was: {e}");
        mc_server::slog!("Perhaps a server is already running on that port?");
        std::process::exit(1);
    });
    let mut host = Host::open(cfg, |net, level| {
        net.files_dir = Some(files.clone());
        // (`DedicatedPlayerManager.<init>`: the ban lists loaded and saved, the operators and the white list loaded, the operators saved)
        net.init_lists();
        for o in &ops {
            net.ops.insert(mc_jvm::JString::from(o.to_lowercase().as_str()), ());
        }
        net.save_ops();
        net.default_game_mode = level.game_type;
        net.hardcore = level.hardcore;
        net.op_level = s.op_permission_level;
        // `force-gamemode` (a returning player is put in the `gamemode` property's mode), `player-idle-timeout` (minutes), `texture-pack`
        // (offered at login), `max-build-height`
        net.force_game_mode = s.force_gamemode;
        net.property_game_mode = s.game_mode_id();
        net.idle_timeout = s.player_idle_timeout;
        net.texture_pack = s.texture_pack.clone();
        net.world_height = s.max_build_height;
        net.command_blocks = s.enable_command_block;
        net.share_skins = s.share_skins;
        net.lod_share_worldgen = s.lod_share_worldgen;
        net.sort_assist = s.sort_assist;
        net.chunk_send_rate = mc_server::chunk_send_rate_for(s.chunk_send_rate);
        // (HZ-2: Auto paces by the client's acks; a dedicated server's links are capped in raw bytes a tick)
        net.chunk_send_auto = mc_server::chunk_send_auto_for(s.chunk_send_rate);
        net.chunk_bytes_cap = mc_server::REMOTE_CHUNK_BYTES_PER_TICK;
        // (SRV-RD: the far ring, 0 = off)
        net.far_max = s.max_lod_render_distance;
        net.far_upload_bytes_per_tick = mc_server::far_upload_bytes_per_tick(s.far_upload_limit);
        net.lod_cache = s.lod_server_cache;
        net.announce_achievements = s.announce_achievements;
        net.stats_survival_only = s.stats_survival_only;
        net.entity_net_smooth = s.entity_net_smooth;
        net.fix_traveller_position = s.fix_traveller_position;
        net.spectator_mode = s.spectator_mode;
        net.ragdoll_physics = s.ragdoll_physics;
        net.ragdoll_mob_odds = s.ragdoll_mob_death_odds;
        net.hardening = s.server_hardening;
        if s.server_hardening {
            // (audit 11-13 row 8: an item's NBT is inflated and parsed up to this size per packet)
            mc_core::nbt::set_net_bytes_cap(mc_core::nbt::NET_HARDENED_BYTES);
        }
        net.network_io_threads = s.network_io_threads;
        net.modern_commands = s.modern_commands;
        net.content_packs = s.content_packs;
        // `DedicatedPlayerManager.<init>`: `white-list`; later `whitelist on|off` writes it back to the file
        net.enforce_whitelist = s.white_list;
        net.properties = Some(props);
        if let Some(lang) = load_lang(jar.as_deref()) {
            net.lang = lang;
        } else {
            mc_server::slog!("(no 1.6.4 jar found: the console shows message keys; --jar FILE gives it English text)");
        }
    })
    .unwrap_or_else(|e| {
        mc_server::slog!("{e}");
        std::process::exit(1);
    });
    let listener = std::rc::Rc::new(std::cell::RefCell::new(listener));
    // ROBUST-NET: `max-connections-per-ip` and `login-timeout` (0 = off)
    {
        let mut l = listener.borrow_mut();
        l.max_connections_per_ip = s.max_connections_per_ip.max(0) as usize;
        l.login_timeout = std::time::Duration::from_secs(s.login_timeout.max(0) as u64);
        // (`max-pending-logins`, `max-pending-per-ip`: connections that have not logged in, in all and per address (IPv6: per /64); 0 = no cap)
        l.cap_loopback_pending = s.server_hardening;
        l.set_pending_caps(s.max_pending_logins.max(0) as usize, s.max_pending_per_ip.max(0) as usize);
    }
    // the extension `voice-enabled` (VOICE): the voice relay's UDP socket beside the game port (the game goes on without voice if it cannot bind)
    match host.server.net().start_voice(&bind_ip, port, &s.voice) {
        Ok(0) => {}
        Ok(udp) => mc_server::slog!("[voice] proximity voice chat on UDP {udp} (the game connection is the fallback)"),
        Err(e) => mc_server::slog!("[voice] proximity voice chat is off: cannot open UDP {}: {e}", if s.voice.port == 0 { port } else { s.voice.port }),
    }
    // the extension `serve-client-updates` (SRV-UPDATE): the signed client update in `<files>/updates/` is announced in the server-list answer and
    // downloaded on the game port. Off, or with no bundle there, the wire is vanilla.
    if s.serve_client_updates {
        // (the signed bundle that came in the zip of this install is served too: installing a new build is all a host does)
        let mut updates = mc_update::server::UpdateServer::new(files.join(mc_update::server::FOLDER), mc_update::COMPAT, mc_update::embedded_pubkey());
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)) {
            updates = updates.with_install_dir(exe_dir.join(mc_update::server::FOLDER));
        }
        if mc_update::embedded_pubkey().is_none() {
            mc_server::slog!("[update] this build has no update key (a dev build): no client update is served");
        } else {
            for n in updates.refresh() {
                mc_server::slog!("[update] {n}");
            }
            match updates.offer() {
                Some(o) => mc_server::slog!(
                    "[update] serving the client update v{} (compat {}, {} MB) from {}",
                    o.version,
                    o.compat,
                    o.size.div_ceil(1 << 20).max(1),
                    if o.from_install { "this install" } else { "the server's updates folder" }
                ),
                None => mc_server::slog!("[update] no client update found (none in this install's updates folder or in {})", updates.dir().display()),
            }
            listener.borrow_mut().updates = Some(updates);
        }
    }
    // vanilla `DedicatedServer.init` after the world loads: the query listener (`enable-query`), then the remote console
    // (`enable-rcon`), both on the address the game listens on (`query::start`, `rcon::start`); their properties are the server's
    let mut query: Option<mc_server::query::QueryServer>;
    let mut rcon: Option<mc_server::rcon::RconServer>;
    {
        let net = host.server.net();
        let mut props = net.properties.take().expect("the server's properties");
        query = if s.enable_query {
            mc_server::slog!("Starting GS4 status listener");
            mc_server::query::start(&mut props, &bind_ip, port as i32, &motd, &save_name, max)
        } else {
            None
        };
        rcon = if s.enable_rcon {
            mc_server::slog!("Starting remote control listener");
            mc_server::rcon::start(&mut props, &bind_ip, port as i32)
        } else {
            None
        };
        net.properties = Some(props);
    }
    // a packet sent early in a long tick (the dimension change) goes out at once (`Net::flush_now`), as vanilla's connection queue has it
    {
        let l = listener.clone();
        host.server.net().eager_flush = Some(std::rc::Rc::new(move |net, idx| {
            let conn = net.players[idx].conn;
            if let Ok(mut l) = l.try_borrow_mut() {
                l.flush_player(net, conn);
            }
        }));
    }
    // the extension `worldgen`, live mode (WG-B5): the loopback admin socket of the World Studio app, only for a world that has a worldgen folder;
    // `<server folder>/worldgen/admin.json` says where it is
    let mut admin = if host.worldgen.is_some() {
        match mc_server::worldgen_admin::AdminServer::start(&files) {
            Ok(a) => {
                mc_server::slog!("World Studio admin socket on 127.0.0.1:{} ({})", a.port(), a.info_file().display());
                Some(a)
            }
            Err(e) => {
                mc_server::slog!("(the World Studio admin socket could not start: {e})");
                None
            }
        }
    } else {
        None
    };
    mc_server::slog!("Done. Listening on {bind_ip}:{port} (type op NAME, then use commands in chat; stop to quit)");
    // the console
    let (tx, rx) = mpsc::channel::<String>();
    // (`pause-when-empty-seconds`: a paused server sleeps on the listener's doorbell; a console line rings it)
    let bell = listener.borrow().doorbell();
    std::thread::spawn(move || {
        console_lines(std::io::stdin().lock(), &tx, &|| bell.notify());
        // (`--managed`: the Server Manager's pipe closed, it crashed or was ended: stop (and save) instead of running on invisibly)
        if managed {
            let _ = tx.send("stop".to_string());
            bell.notify();
        }
    });
    // SAVE-AUDIT 1: Ctrl+C / SIGTERM / console close stop the server like `stop` (everything is saved first)
    mc_server::shutdown_signal::install();
    // SAVE-FIX F6: a blocking save that takes long prints `Saving the world: N/M region files` every 5 s (a watcher that kills a silent
    // stop - the Linux agent after 90 s - sees that it is alive)
    {
        let last = std::sync::Mutex::new(Instant::now());
        mc_core::save_health::set_progress_callback(Some(Box::new(move |done, total| {
            let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
            if done > 0 && done < total && last.elapsed() >= Duration::from_secs(5) {
                *last = Instant::now();
                mc_server::slog!("Saving the world: {done}/{total} region files");
            } else if done == 0 || done >= total {
                *last = Instant::now();
            }
        })));
    }
    let tick = Duration::from_millis(50);
    let mut next = Instant::now();
    // `lastWarnTime`: "Can't keep up!" at most once in 15 s, as `MinecraftServer.run` (user 2026-11-08: it spammed the console)
    let mut last_warn: Option<Instant> = None;
    // `MC_TICKSTAT=SECONDS`: the tick times and the memory every SECONDS (a playtest aid; nothing else changes)
    let mut tickstat = mc_server::tickstat::TickStat::from_env();
    // the extension `pause-when-empty-seconds`: 0 is off, and the loop below is then the one it always was
    let mut pause = mc_server::pause_empty::EmptyPause::new(s.pause_when_empty_seconds);
    loop {
        let work_started = Instant::now();
        // `MinecraftServer.run`: whatever the tick loop throws is caught here (a panic: a feature that is not ported)
        let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if mc_server::shutdown_signal::requested() && !host.server.net().stop_requested {
                mc_server::slog!("Stop signal received: saving and stopping");
                host.server.net().stop_requested = true;
            }
            while let Ok(cmd) = rx.try_recv() {
                if !cmd.is_empty() {
                    // (queued: it runs at the end of the next tick's worlds, as `DedicatedServer.queueCommand` does)
                    host.server.net().pending_console.push(cmd);
                }
            }
            if let Some(a) = admin.as_mut() {
                a.poll(&mut host);
            }
            // (`Listener::poll` before and after the tick: login and 255 between ticks)
            let stop = host.tick(|server| {
                listener.borrow_mut().poll(server);
                if let Some(q) = query.as_mut() {
                    q.poll(server);
                }
                if let Some(r) = rcon.as_mut() {
                    r.poll(server);
                }
            });
            if mc_core::memstat::enabled() && host.server.net().ticks % 600 == 0 {
                let t = host.server.net().ticks;
                mc_core::memstat::report(&format!("server t={t}"), &host.server.mem_counts());
            }
            stop
        }));
        if let Some(t) = tickstat.as_mut() {
            let n = host.server.net();
            t.record(work_started.elapsed(), n.players.len(), n.ticks);
            // (LOD-SERVER-CACHE: what the LOD service did, with the tick stats)
            if n.ticks % 200 == 0 {
                if let Some(line) = n.lod_report() {
                    mc_server::slog!("[lod-server] {line}");
                }
            }
        }
        match step {
            Ok(true) => {
                if let Some(t) = tickstat.as_mut() {
                    t.report("final");
                }
                // `PlayerManager.onServerClosed` (`MinecraftServer.shutdown`): everybody still in is kicked with "Server closed"
                // (the worlds and players are saved already), and the kicks are written before the process ends
                let closed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    host.server.close_connections("Server closed");
                    for _ in 0..10 {
                        listener.borrow_mut().poll(&mut host.server);
                        std::thread::sleep(Duration::from_millis(30));
                    }
                    // (the threaded transport: the writers get a moment to finish the kicks; inline: nothing to wait for)
                    listener.borrow_mut().shutdown(Duration::from_millis(300));
                }));
                if closed.is_err() {
                    mc_server::slog!("(the players could not be told that the server closed)");
                }
                mc_server::shutdown_signal::mark_done();
                return;
            }
            Ok(false) => {}
            Err(payload) => {
                host.crash(payload);
                mc_server::shutdown_signal::mark_done();
                std::process::exit(1);
            }
        }
        // `pause-when-empty-seconds`: nobody on for that long: save, stop ticking, serve the sockets until somebody joins
        if pause.enabled() {
            let players = host.server.net().players.len();
            let blocked = admin.as_ref().is_some_and(|a| a.clients() > 0);
            if pause.observe(players, blocked, Instant::now()) {
                let paused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    host.save_for_pause();
                    pause.enter();
                    mc_server::slog!("[pause] paused: nobody was on for {} s, the world is saved (the server list still answers; the next join resumes at once)", pause.after().map_or(0, |d| d.as_secs()));
                    let cap = if query.is_some() || rcon.is_some() {
                        mc_server::pause_empty::POLLED_CAP
                    } else if admin.is_some() {
                        mc_server::pause_empty::ADMIN_CAP
                    } else {
                        mc_server::pause_empty::IDLE_CAP
                    };
                    let resume = mc_server::pause_empty::wait_paused(
                        &mut host,
                        &mut listener.borrow_mut(),
                        &rx,
                        cap,
                        &mut |server| {
                            if let Some(q) = query.as_mut() {
                                q.poll(server);
                            }
                            if let Some(r) = rcon.as_mut() {
                                r.poll(server);
                            }
                        },
                        &|| {
                            if mc_server::shutdown_signal::requested() {
                                Some(mc_server::pause_empty::Resume::Stop)
                            } else if admin.as_ref().is_some_and(|a| a.clients() > 0) {
                                Some(mc_server::pause_empty::Resume::Studio)
                            } else {
                                None
                            }
                        },
                    );
                    match resume {
                        mc_server::pause_empty::Resume::Player => mc_server::slog!("[pause] resumed: a player is logging in"),
                        mc_server::pause_empty::Resume::Console(line) => {
                            mc_server::slog!("[pause] resumed: the console command `{line}` needs the world");
                            host.server.net().pending_console.push(line);
                        }
                        mc_server::pause_empty::Resume::Stop => mc_server::slog!("[pause] resumed: the server is stopping"),
                        mc_server::pause_empty::Resume::Studio => mc_server::slog!("[pause] resumed: a World Studio client connected"),
                    }
                }));
                if let Err(payload) = paused {
                    host.crash(payload);
                    mc_server::shutdown_signal::mark_done();
                    std::process::exit(1);
                }
                pause.leave(Instant::now());
                // (no "Can't keep up!" for the time spent paused: the next tick is due now)
                next = Instant::now();
                continue;
            }
        }
        next += tick;
        let now = Instant::now();
        if next > now {
            // (the sockets are polled through the wait: a keep-alive answer is stamped when it arrives)
            listener.borrow_mut().poll_until(&mut host.server, next, || {});
        } else if now - next > Duration::from_secs(2) && last_warn.is_none_or(|w| now - w >= Duration::from_secs(15)) {
            // (vanilla caps the gap only when its warning is due: within 15 s of the last one a long gap is ticked in full)
            mc_server::slog!("Can't keep up! Did the system time change, or is the server overloaded?");
            last_warn = Some(now);
            next = now;
        }
    }
}

/// The console reader: every line of `input` (trimmed; an invalid UTF-8 byte is read as U+FFFD, the line still runs) goes to `tx`, then `bell` rings the
/// listener's doorbell. Only the end of the input (or a closed `tx`, or an I/O error that cannot be retried) ends it; an interrupted read is retried with
/// the bytes it had already read kept. (`read_line` failed on invalid UTF-8 and the old loop took that for the end of the console.)
fn console_lines(mut input: impl std::io::BufRead, tx: &mpsc::Sender<String>, bell: &dyn Fn()) {
    let mut line: Vec<u8> = Vec::new();
    loop {
        match input.read_until(b'\n', &mut line) {
            Ok(0) => return,
            Ok(_) => {
                if tx.send(String::from_utf8_lossy(&line).trim().to_string()).is_err() {
                    return;
                }
                bell();
                line.clear();
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        }
    }
}

/// `--art-scan`: the exit code (0 = `custom_art/uses.json` written). The lines are what the Server Manager shows (the same `[art] scan ...` lines as the console command).
fn art_scan_command(world: &std::path::Path) -> i32 {
    use mc_server::art_scan as scan;
    println!("[art] scan started regions={} loaded_chunks=0 players=0", scan::count_regions(world));
    let mut last = std::time::Instant::now();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let uses = scan::scan_world(world, now, &mut |p| {
        if last.elapsed() >= std::time::Duration::from_secs(scan::PROGRESS_SECS) {
            last = std::time::Instant::now();
            println!("[art] scan progress regions={}/{} chunks={} memory=0/0", p.regions_done, p.regions, p.chunks);
        }
    });
    match uses.and_then(|u| u.save(&world.join("custom_art")).map(|()| u).map_err(|e| format!("could not write uses.json: {e}"))) {
        Ok(u) => {
            println!("{}", scan::done_line(&u));
            0
        }
        Err(e) => {
            println!("[art] scan failed {e}");
            mc_server::slog!("The scan failed: {e}");
            1
        }
    }
}

/// The English text of the console (`lang/en_US.lang` of a 1.6.4 jar): `--jar`, else the jars in `vendor-private/1.6.4`.
/// `--upgrade-world`: the exit code (0 = upgraded). The lines are what the Server Manager shows.
fn upgrade_world_command(dir: &std::path::Path, preset: &str, range: Option<&str>) -> i32 {
    use mc_core::worldgen_upgrade as upg;
    let bounds = match range {
        None | Some("tall") => Ok(mc_worldgen_config::WorldBounds::TALL),
        Some(r) => r
            .split_once(':')
            .and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))
            .ok_or_else(|| format!("--range {r}: use tall or <min_y>:<max_y>, e.g. -128:512"))
            .and_then(|(a, b)| mc_worldgen_config::WorldBounds::new(a, b)),
    };
    let bounds = match bounds {
        Ok(b) => b,
        Err(e) => {
            mc_server::slog!("{e}");
            return 1;
        }
    };
    println!("{}", upg::warning(bounds));
    println!("Making the backup of {} ...", dir.display());
    let opts = upg::UpgradeOptions { bounds, preset: preset.to_string(), owner: false, deep_biome: true };
    match upg::upgrade_world(dir, &opts) {
        Ok(report) => {
            println!("{}", report.summary());
            println!("Done. Turn on worldgen (server.properties) and start the server to play the deep & tall world.");
            0
        }
        Err(e) => {
            mc_server::slog!("The world was not upgraded: {e}");
            1
        }
    }
}

fn load_lang(jar: Option<&std::path::Path>) -> Option<mc_server::commands::Lang> {
    let mut candidates: Vec<PathBuf> = jar.map(|j| vec![j.to_path_buf()]).unwrap_or_default();
    for base in [".", "..", "../..", "../../.."] {
        for name in ["server.jar", "client.jar"] {
            candidates.push(PathBuf::from(base).join("vendor-private").join("1.6.4").join(name));
        }
    }
    for c in candidates {
        let Ok(f) = std::fs::File::open(&c) else { continue };
        let Ok(mut z) = zip::ZipArchive::new(f) else { continue };
        for entry in ["assets/minecraft/lang/en_US.lang", "lang/en_US.lang"] {
            if let Ok(mut e) = z.by_name(entry) {
                let mut bytes = Vec::new();
                if std::io::Read::read_to_end(&mut e, &mut bytes).is_ok() {
                    return Some(mc_server::commands::Lang::load(&bytes));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{BufRead, Read};

    fn run(input: impl BufRead) -> (Vec<String>, usize) {
        let (tx, rx) = mpsc::channel();
        let rings = Cell::new(0);
        console_lines(input, &tx, &|| rings.set(rings.get() + 1));
        drop(tx);
        (rx.iter().collect(), rings.get())
    }

    #[test]
    fn console_an_invalid_utf8_line_is_read_lossy_and_the_console_goes_on() {
        let (lines, rings) = run(&b"list\nsay h\xffi\n  stop  \r\nlast"[..]);
        assert_eq!(lines, ["list", "say h\u{fffd}i", "stop", "last"]);
        assert_eq!(rings, 4);
        assert_eq!(run(&b""[..]).0.len(), 0, "EOF ends it");
    }

    /// A reader that fails with `Interrupted` before every chunk (and so in the middle of a line).
    struct Flaky<'a> {
        data: &'a [u8],
        pos: usize,
        fail: bool,
    }
    impl Read for Flaky<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let b = self.fill_buf()?;
            let n = b.len().min(buf.len());
            buf[..n].copy_from_slice(&b[..n]);
            self.consume(n);
            Ok(n)
        }
    }
    impl BufRead for Flaky<'_> {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            self.fail = !self.fail;
            if self.fail {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            // three bytes at a time, so a line is split across reads
            let end = (self.pos + 3).min(self.data.len());
            Ok(&self.data[self.pos..end])
        }
        fn consume(&mut self, n: usize) {
            self.pos += n;
        }
    }

    #[test]
    fn console_an_interrupted_read_is_retried_and_keeps_the_partial_line() {
        let (lines, _) = run(Flaky { data: b"say hello\nlist\n", pos: 0, fail: false });
        assert_eq!(lines, ["say hello", "list"]);
    }

    #[test]
    fn console_a_closed_receiver_ends_the_reader() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        console_lines(&b"a\nb\n"[..], &tx, &|| {});
    }
}
