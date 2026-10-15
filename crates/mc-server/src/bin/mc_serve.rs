//! A server the original 1.6.4 client can join:
//! `mc_serve [--world DIR] [--host H] [--port P] [--seed N] [--view D] [--max N] [--motd TEXT] [--op NAME]... [--files DIR] [--jar FILE]`.
//! Offline accounts only (online-mode=false). The world lives in DIR (default `world-rs`): Anvil region files and
//! level.dat, loaded when present, saved every 900 ticks and on `save-all` / `stop` (typed on the console, which takes every
//! vanilla command: `op NAME`, `give`, `gamemode`, `time set day`, ...; operators also type them in chat, with a slash).
//! `ops.txt`, `white-list.txt`, `banned-players.txt` and `banned-ips.txt` live in `--files` (default the current folder);
//! `--jar` (a 1.6.4 client or server jar, found in `vendor-private/1.6.4` by default) gives the console English text.
//! `server.properties` in `--files` is read as `DedicatedServer.init()` reads it (see `mc_server::settings`): the options above
//! override it; a value this server cannot honour (`unsupported()`) stops the start with the line to change. Packets
//! whose handling is not ported are ignored; features that are not ported panic (the server stops, with the reason).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::level::{LevelLoad, NewLevel};
use mc_core::world::storage::RegionStorage;
use mc_core::world::World;
use mc_server::netio::Listener;
use mc_server::properties::ServerProperties;
use mc_server::settings::{level_seed, unseeded_random_long, world_type_key, CommandLine, DedicatedSettings};
use mc_server::Server;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The world folder (and `LevelName`) when neither `--world` nor `level-name` says (vanilla: "world"; this server's folder is
/// gitignored under this name).
const DEFAULT_LEVEL_NAME: &str = "world-rs";

fn generator_type(name: &str) -> WorldGeneratorType {
    match name {
        "largeBiomes" => WorldGeneratorType::LargeBiomes,
        "default_1_1" => WorldGeneratorType::Default11,
        "default" | "" => WorldGeneratorType::Default,
        other => panic!("the {other} world type is not ported"),
    }
}

fn save(server: &mut Server, dir: &std::path::Path, level: &NewLevel) {
    server.save_players();
    if let Err(e) = server.world.save_all_chunks() {
        eprintln!("Saving the chunks failed: {e}");
    }
    // (the Nether's chunks: DIM-1/region)
    if let Err(e) = server.with_nether(|w| w.save_all_chunks()) {
        eprintln!("Saving the Nether's chunks failed: {e}");
    }
    // (the End's chunks: DIM1/region)
    if let Err(e) = server.with_end(|w| w.save_all_chunks()) {
        eprintln!("Saving the End's chunks failed: {e}");
    }
    save_villages(server, dir);
    save_scoreboard(server, dir);
    save_maps(server, dir);
    // (`WorldData.writeNbt`: LastPlayed is the clock at the save)
    let mut stamped = level.clone();
    stamped.last_played = now_millis();
    write_level_dat(dir, &server.world.level_dat(&stamped));
}

/// `System.currentTimeMillis()`.
fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// `AlphaWorldStorage.saveData`: the data goes to `level.dat_new`, the previous `level.dat` becomes `level.dat_old`, the new file
/// becomes `level.dat`. (The original renames the old file away first, leaving a moment without a level.dat; here the old file is
/// copied and the new one renamed over it: the folder ends up the same, and a crash never leaves it without a level.dat.)
fn write_level_dat(dir: &std::path::Path, bytes: &[u8]) {
    let (new, old, dat) = (dir.join("level.dat_new"), dir.join("level.dat_old"), dir.join("level.dat"));
    if let Err(e) = std::fs::write(&new, bytes) {
        eprintln!("Saving level.dat failed: {e}");
        return;
    }
    if dat.exists() {
        let _ = std::fs::copy(&dat, &old);
    }
    if let Err(e) = std::fs::rename(&new, &dat) {
        eprintln!("Saving level.dat failed: {e}");
        let _ = std::fs::remove_file(&new);
    }
}

/// `SavedDataStorage.saveAllData` for the villages: `data/villages.dat` (gzip, `{data: ...}`) when it changed.
fn save_villages(server: &mut Server, dir: &std::path::Path) {
    if !server.world.villages.dirty {
        return;
    }
    use mc_core::nbt::{Nbt, NbtCompound};
    let mut root = NbtCompound::new();
    root.put("data", Nbt::Compound(server.world.villages.to_nbt()));
    let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Saving the villages failed: {e:?}");
            return;
        }
    };
    let gz = mc_core::compression::gzip_compress(&raw);
    let data = dir.join("data");
    let tmp = data.join("villages.dat.tmp");
    let result = std::fs::create_dir_all(&data).and_then(|_| std::fs::write(&tmp, gz)).and_then(|_| std::fs::rename(&tmp, data.join("villages.dat")));
    match result {
        Ok(()) => server.world.villages.dirty = false,
        Err(e) => eprintln!("Saving the villages failed: {e}"),
    }
}

/// `SavedDataStorage.saveAllData` for the scoreboard: `data/scoreboard.dat` (gzip, `{data: ...}`) when it changed.
fn save_scoreboard(server: &mut Server, dir: &std::path::Path) {
    if !server.world.scoreboard.dirty {
        return;
    }
    use mc_core::nbt::{Nbt, NbtCompound};
    let mut root = NbtCompound::new();
    root.put("data", Nbt::Compound(server.world.scoreboard.to_nbt()));
    let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Saving the scoreboard failed: {e:?}");
            return;
        }
    };
    let gz = mc_core::compression::gzip_compress(&raw);
    let data = dir.join("data");
    let tmp = data.join("scoreboard.dat.tmp");
    let result = std::fs::create_dir_all(&data).and_then(|_| std::fs::write(&tmp, gz)).and_then(|_| std::fs::rename(&tmp, data.join("scoreboard.dat")));
    match result {
        Ok(()) => server.world.scoreboard.dirty = false,
        Err(e) => eprintln!("Saving the scoreboard failed: {e}"),
    }
}

/// `SavedDataStorage.saveAllData` for the maps: `data/map_N.dat` (gzip, `{data: ...}`) of each changed one, and
/// `data/idcounts.dat` (uncompressed: the last id handed out for "map").
fn save_maps(server: &mut Server, dir: &std::path::Path) {
    use mc_core::nbt::{Nbt, NbtCompound};
    let data = dir.join("data");
    let ids: Vec<i32> = server.world.maps.iter().filter(|(_, m)| m.dirty).map(|(id, _)| *id).collect();
    for id in ids {
        let mut root = NbtCompound::new();
        root.put("data", Nbt::Compound(server.world.maps[&id].to_nbt()));
        let raw = match mc_core::nbt::write(&mc_core::nbt::NamedCompound { name: mc_jvm::JString::new(), compound: root }) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("Saving map_{id} failed: {e:?}");
                continue;
            }
        };
        let gz = mc_core::compression::gzip_compress(&raw);
        let tmp = data.join(format!("map_{id}.dat.tmp"));
        let result = std::fs::create_dir_all(&data).and_then(|_| std::fs::write(&tmp, gz)).and_then(|_| std::fs::rename(&tmp, data.join(format!("map_{id}.dat"))));
        match result {
            Ok(()) => server.world.maps.get_mut(&id).expect("the map").dirty = false,
            Err(e) => eprintln!("Saving map_{id} failed: {e}"),
        }
    }
    if let Some(count) = server.world.map_count {
        let mut c = NbtCompound::new();
        c.put("map", Nbt::Short(count));
        if let Ok(raw) = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &c) {
            let _ = std::fs::create_dir_all(&data).and_then(|_| std::fs::write(data.join("idcounts.dat"), raw));
        }
    }
}

/// `World.<init>` / `SavedDataStorage`: `idcounts.dat` and every `data/map_N.dat` (the original loads a map when an item asks
/// for it; the result is the same).
fn load_maps(world: &mut World, dir: &std::path::Path) {
    let data = dir.join("data");
    if let Ok(bytes) = std::fs::read(data.join("idcounts.dat")) {
        match mc_core::nbt::read(&bytes) {
            Ok(root) => {
                if let Some(mc_core::nbt::Nbt::Short(c)) = root.compound.get("map") {
                    world.map_count = Some(*c);
                }
            }
            Err(e) => eprintln!("Failed to load idcounts.dat: {e:?}"),
        }
    }
    let Ok(entries) = std::fs::read_dir(&data) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_prefix("map_").and_then(|n| n.strip_suffix(".dat")).and_then(|n| n.parse::<i32>().ok()) else { continue };
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(m) = root.compound.get_compound("data").and_then(mc_core::world::MapData::from_nbt) {
                    world.maps.insert(id, m);
                }
            }
            Err(e) => eprintln!("Failed to load map_{id}.dat: {e:?}"),
        }
    }
}

/// `ServerWorld.<init>`: `savedDataStorage.load(SavedScoreboardData.class, "scoreboard")`.
fn load_scoreboard(world: &mut World, dir: &std::path::Path) {
    if let Ok(bytes) = std::fs::read(dir.join("data").join("scoreboard.dat")) {
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(d) = root.compound.get_compound("data") {
                    world.scoreboard.read_nbt(d);
                }
            }
            Err(e) => eprintln!("Failed to load scoreboard.dat: {e:?}"),
        }
    }
}

/// `World.<init>`: `savedDataStorage.load(SavedVillageData.class, "villages")`.
fn load_villages(world: &mut World, dir: &std::path::Path) {
    if let Ok(bytes) = std::fs::read(dir.join("data").join("villages.dat")) {
        match mc_core::nbt::read_compressed(&bytes) {
            Ok(root) => {
                if let Some(d) = root.compound.get_compound("data") {
                    world.villages = mc_core::village::VillageSet::from_nbt(d);
                }
            }
            Err(e) => eprintln!("Failed to load villages.dat: {e:?}"),
        }
    }
}

fn main() {
    mc_server::crash::install_panic_hook();
    let mut seed_arg: Option<i64> = None;
    let mut port_arg: Option<u16> = None;
    let mut view_arg: Option<i32> = None;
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
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("a value after the option");
        match a.as_str() {
            "--seed" => seed_arg = Some(v().parse().expect("a number")),
            "--port" => port_arg = Some(v().parse().expect("a port")),
            "--view" => view_arg = Some(v().parse().expect("a number")),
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
            other => panic!("unknown option {other}"),
        }
    }
    // server.properties in the --files dir (`ServerProperties`): read as `DedicatedServer.init()` reads it, a missing key written
    // back with its default. What the command line names is not read (vanilla: `-port`, `--world`).
    let mut props = ServerProperties::load(&files.join("server.properties")).unwrap_or_else(|e| {
        eprintln!("{e}");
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
    let unsupported = s.unsupported();
    if !unsupported.is_empty() {
        eprintln!("server.properties asks for things this server does not have:");
        for u in &unsupported {
            eprintln!("  {u}");
        }
        eprintln!("Change those lines (or remove them) and start again.");
        std::process::exit(1);
    }
    if s.online_mode {
        eprintln!("**** online-mode=true is not supported: mc_serve has offline accounts only (a username is not authenticated). Running offline.");
    }
    let port: u16 = port_arg.unwrap_or_else(|| {
        let p = s.server_port.unwrap_or(25565);
        u16::try_from(p).unwrap_or_else(|_| {
            eprintln!("server-port={p} is not a port");
            std::process::exit(1);
        })
    });
    let view = view_arg.unwrap_or(s.view_distance);
    let max = max_arg.unwrap_or(s.max_players);
    let spawn_protection = spawn_protection_arg.unwrap_or(s.spawn_protection);
    let motd = motd_arg.unwrap_or_else(|| s.motd.clone());
    let monsters = !no_monsters && s.spawn_monsters;
    // loopback by default (no firewall prompt; vanilla listens on every address); --host 0.0.0.0 or server-ip for LAN players
    let host = host_arg.unwrap_or_else(|| if s.server_ip.is_empty() { "127.0.0.1".to_string() } else { s.server_ip.clone() });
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
    let dat = std::fs::read(dir.join("level.dat")).ok();
    let old = std::fs::read(dir.join("level.dat_old")).ok();
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1);
    let (mut world, mut level) = match mc_core::level::load_level(dat.as_deref(), old.as_deref()) {
        LevelLoad::Loaded { data, .. } => {
            // (`MinecraftServer.convertWorld`: a level.dat whose `version` is not 19133 - an Alpha or McRegion world, or a file with
            // no `version` - is converted to the Anvil format before loading)
            if data.version != 19133 {
                eprintln!(
                    "{}: level.dat has version {} (the Anvil format is 19133). The original converts such a world when it loads it; that is not ported.",
                    dir.display(),
                    data.version
                );
                std::process::exit(1);
            }
            eprintln!("Loading {} (seed {})", dir.display(), data.seed);
            // (`new WorldData(nbt)`: "default" read with generatorVersion 0 is the 1.1 generator)
            let name = data.generator_key().to_string();
            let mut world = World::new(true);
            world.seed_unpinned(t);
            world.source = Some(Box::new(mc_core::world::ChunkSource::new(data.seed, generator_type(&name), data.map_features)));
            world.storage = Some(RegionStorage::new(&dir));
            load_villages(&mut world, &dir);
            load_scoreboard(&mut world, &dir);
            load_maps(&mut world, &dir);
            // GameRules (level.dat)
            for (k, v) in &data.game_rules {
                world.game_rules.set(&k.to_string_lossy(), &v.to_string_lossy());
                world.apply_game_rule(&k.to_string_lossy());
            }
            world.spawn_point = data.spawn;
            world.time = data.time;
            world.day_time = data.day_time;
            world.weather.rain_time = data.rain_time;
            world.weather.raining = data.raining;
            world.weather.thunder_time = data.thunder_time;
            world.weather.thundering = data.thundering;
            mc_core::server::prepare_spawn_area(&mut world, data.spawn);
            // (`MinecraftServer.loadWorld`: a dedicated server sets every world's default game mode from `gamemode`;
            // `World.<init>`: `data.setName(name)`)
            let level = NewLevel::from_loaded(&data, &world_name, s.game_mode_id());
            (world, level)
        }
        LevelLoad::Crash(e) => panic!("{e}"),
        _ => {
            eprintln!("Preparing the spawn area of a new world in {} (seed {seed}) ...", dir.display());
            let type_key = world_type_key(&s.level_type);
            let started = mc_core::server::start_with(seed, generator_type(type_key), s.generate_structures);
            let mut world = started.world;
            world.seed_unpinned(t);
            world.storage = Some(RegionStorage::new(&dir));
            let level = NewLevel {
                seed,
                generator_name: type_key.into(),
                generator_options: s.generator_settings.clone(),
                game_type: s.game_mode_id(),
                map_features: s.generate_structures,
                spawn: started.spawn,
                level_name: world_name.clone(),
                hardcore: false,
                allow_commands: false,
                last_played: 0,
                size_on_disk: 0,
            };
            (world, level)
        }
    };
    // World.randomTickLcg and the ambient sound cooldown: fresh per run in the original
    let r = mc_jvm::JavaRandom::new(t);
    world.random_tick_lcg = r.next_int();
    world.ambient_sound_cooldown = r.next_int_bounded(12000);
    // the container blocks' own Randoms (unseeded in the original)
    world.container_seed = r.next_long();
    // World.getCalendar() (bats near Halloween): today's date, in UTC (the original uses the local time zone)
    world.calendar = civil_date(t.div_euclid(1_000_000_000).div_euclid(86_400));
    world.init_weather_and_darkness();
    // (`MinecraftServer.setDifficulty`: a hardcore world is difficulty 3 with every spawn allowed; else the `difficulty` property and
    // `setAllowedMobSpawns(isMonsterSpawningEnabled(), spawnAnimals)`. The Nether and the End made below copy the overworld's)
    if level.hardcore {
        world.difficulty = 3;
        world.set_allowed_mob_spawns(true, true);
    } else {
        world.difficulty = s.difficulty;
        world.set_allowed_mob_spawns(monsters, s.spawn_animals);
    }
    world.pvp = s.pvp;
    let mut server = Server::new(world, view, max, spawn_protection);
    // the Nether: its Randoms are unseeded in the original
    server.enable_nether(level.seed, t ^ 0x4E45_5448, r.next_int(), r.next_int_bounded(12000));
    server.with_nether(|w| w.storage = Some(RegionStorage::new(dir.join("DIM-1"))));
    // the End: likewise (its chunks under DIM1)
    server.enable_end(level.seed, t ^ 0x454E_4420, r.next_int(), r.next_int_bounded(12000));
    server.with_end(|w| w.storage = Some(RegionStorage::new(dir.join("DIM1"))));
    server.net().net_mode = true;
    server.track_existing_entities();
    server.net().player_dir = Some(dir.join("players"));
    server.net().keepalive_random = mc_jvm::JavaRandom::new(t ^ 0x5DEECE66D);
    server.net().allow_flight = allow_flight;
    // (hidden test hook of tests/crash_safety.rs: MC_SERVE_TEST_PANIC_TICK=N makes server tick N panic)
    if let Ok(v) = std::env::var("MC_SERVE_TEST_PANIC_TICK") {
        server.net().test_panic_tick = v.parse().ok();
    }
    // the commands: the operators / ban lists / white list files, the level's default game mode, the English text of the console
    {
        let net = server.net();
        net.files_dir = Some(files.clone());
        net.load_ops();
        net.load_bans();
        net.load_whitelist();
        for o in &ops {
            net.ops.insert(mc_jvm::JString::from(o.to_lowercase().as_str()), ());
        }
        net.save_ops();
        net.default_game_mode = level.game_type;
        net.hardcore = level.hardcore;
        net.op_level = s.op_permission_level;
        net.command_blocks = s.enable_command_block;
        // `DedicatedPlayerManager.<init>`: `white-list`; later `whitelist on|off` writes it back to the file
        net.enforce_whitelist = s.white_list;
        net.properties = Some(props);
        if let Some(lang) = load_lang(jar.as_deref()) {
            net.lang = lang;
        } else {
            eprintln!("(no 1.6.4 jar found: the console shows message keys; --jar FILE gives it English text)");
        }
    }
    std::fs::create_dir_all(&dir).expect("the world directory");
    save(&mut server, &dir, &level);
    let mut listener = Listener::bind(&host, port, &motd).expect("the port is free");
    eprintln!("Done. Listening on {host}:{port} (type op NAME, then use commands in chat; stop to quit)");
    // the console
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        while stdin.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            let _ = tx.send(line.trim().to_string());
            line.clear();
        }
    });
    let tick = Duration::from_millis(50);
    let mut next = Instant::now();
    loop {
        // `MinecraftServer.run`: whatever the tick loop throws is caught here (a panic: a feature that is not ported)
        let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while let Ok(cmd) = rx.try_recv() {
                if !cmd.is_empty() {
                    // (queued: it runs at the end of the next tick's worlds, as `DedicatedServer.queueCommand` does)
                    server.net().pending_console.push(cmd);
                }
            }
            listener.poll(&mut server);
            server.tick();
            listener.poll(&mut server);
            server.net().console_lines.clear();
            // MinecraftServer.tick: every 900 ticks the worlds are saved (save-off keeps the chunks; the players are saved)
            if server.net().ticks % 900 == 0 {
                if server.net().saving_disabled {
                    server.save_players();
                } else {
                    level.game_type = server.net().default_game_mode;
                    save(&mut server, &dir, &level);
                }
            }
            // `save-all` / `stop` ask for it; the players, the worlds and the data files are written after the tick
            let (save_asked, stop_asked) = {
                let net = server.net();
                (std::mem::take(&mut net.save_requested), net.stop_requested)
            };
            if save_asked || stop_asked {
                level.game_type = server.net().default_game_mode;
                save(&mut server, &dir, &level);
            }
            stop_asked
        }));
        match step {
            Ok(true) => return,
            Ok(false) => {}
            Err(payload) => {
                crash(&mut server, &mut level, &dir, &files, payload);
                std::process::exit(1);
            }
        }
        next += tick;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_secs(2) {
            eprintln!("Can't keep up! Did the system time change, or is the server overloaded?");
            next = now;
        }
    }
}

/// `MinecraftServer.run`'s `catch (Throwable)` and `finally`: the crash report is written to `FILES/crash-reports/`, then
/// `shutdown()` saves the players and the worlds (the state the panic left; a panic of the save itself is reported, not fatal).
fn crash(server: &mut Server, level: &mut NewLevel, dir: &std::path::Path, files: &std::path::Path, payload: Box<dyn std::any::Any + Send>) {
    let message = mc_server::crash::payload_message(&*payload);
    eprintln!("Encountered an unexpected exception: {message}");
    let record = mc_server::crash::last_panic().unwrap_or(mc_server::crash::PanicRecord { message, ..Default::default() });
    let ticks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| server.net().ticks)).unwrap_or(-1);
    match mc_server::crash::write_crash_report(files, "Exception in server tick loop", &record, ticks) {
        Ok(path) => eprintln!("This crash report has been saved to: {}", path.display()),
        Err(e) => eprintln!("We were unable to save this crash report to disk: {e}"),
    }
    eprintln!("Stopping server");
    let saved = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if !server.recover_after_panic() {
            eprintln!("(the dimensions could not be put back in place: saving what is there)");
        }
        eprintln!("Saving players and worlds");
        level.game_type = server.net().default_game_mode;
        save(server, dir, level);
    }));
    if saved.is_err() {
        eprintln!("Saving after the crash failed");
    }
}

/// The English text of the console (`lang/en_US.lang` of a 1.6.4 jar): `--jar`, else the jars in `vendor-private/1.6.4`.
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

/// (month, day) of the day `days` after 1970-01-01 (the proleptic Gregorian calendar).
fn civil_date(days: i64) -> (i32, i32) {
    // Howard Hinnant's days_from_civil, inverted
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m as i32, d as i32)
}

