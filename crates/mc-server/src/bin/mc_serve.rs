//! A server the original 1.6.4 client can join:
//! `mc_serve [--world DIR] [--host H] [--port P] [--seed N] [--view D] [--max N] [--motd TEXT]`.
//! Offline accounts only (online-mode=false). The world lives in DIR (default `world-rs`): Anvil region files and
//! level.dat, loaded when present, saved every 900 ticks and on `save-all` / `stop` (typed on the console). Packets
//! whose handling is not ported are ignored; features that are not ported panic (the server stops, with the reason).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::level::{LevelLoad, NewLevel};
use mc_core::world::storage::RegionStorage;
use mc_core::world::World;
use mc_server::netio::Listener;
use mc_server::Server;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn generator_type(name: &str) -> WorldGeneratorType {
    match name {
        "largeBiomes" => WorldGeneratorType::LargeBiomes,
        "default_1_1" => WorldGeneratorType::Default11,
        "default" | "" => WorldGeneratorType::Default,
        other => panic!("the {other} world type is not ported"),
    }
}

/// The console's `give <player> <id> [count] [damage]` (as the original's `CommandGive`, without the messages): the stack goes into
/// the player's inventory; the tick sends the changed slots.
fn give_command(server: &mut Server, line: &str) {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let num = |i: usize, d: i32| parts.get(i).and_then(|s| s.parse::<i32>().ok()).unwrap_or(d);
    if parts.len() < 3 {
        eprintln!("Usage: give <player> <id> [count] [damage]");
        return;
    }
    let (id, count, damage) = (num(2, 0), num(3, 1), num(4, 0));
    let name = parts[1].to_string();
    let given = server.with_net(|net, world| {
        let eid = net.players.iter().find(|p| p.name == name)?.eid;
        Some(mc_server::handler::with_player(world, eid, |_, p| {
            let mut stack = mc_core::item::ItemStack::new(id, count, damage);
            p.inventory.add_item(&mut stack, false)
        }))
    });
    match given {
        Some(_) => eprintln!("Given {count} of item {id} to {name}"),
        None => eprintln!("That player cannot be found"),
    }
}

/// `gamemode <0|1|2> <player>` (`CommandGameMode`): the abilities and the game event 3 go to the player.
fn gamemode_command(server: &mut Server, line: &str) {
    let parts: Vec<&str> = line.split_whitespace().collect();
    let (Some(mode), Some(name)) = (parts.get(1).and_then(|s| s.parse::<i32>().ok()).filter(|m| (0..=2).contains(m)), parts.get(2)) else {
        eprintln!("Usage: gamemode <0|1|2> <player>");
        return;
    };
    let idx = server.with_net(|net, _| net.players.iter().position(|p| p.name == *name));
    match idx {
        Some(idx) => {
            let tick = server.net().ticks;
            server.set_game_mode_at(idx, tick, mode);
            eprintln!("Set {name}'s game mode to {mode}");
        }
        None => eprintln!("That player cannot be found"),
    }
}

/// `tp <player> <x> <y> <z>` (`CommandServerTp`): the player is put there (its feet at y) and told (`ServerPlayNetworkHandler.teleport`).
fn tp_command(server: &mut Server, line: &str) {
    let parts: Vec<&str> = line.split_whitespace().collect();
    // (`CommandBase.func_82368_a`: a coordinate written without a decimal point is the middle of its block: 0.5 is added)
    let num = |i: usize| parts.get(i).and_then(|s| s.parse::<f64>().ok().map(|v| if s.contains('.') { v } else { v + 0.5 }));
    let (Some(x), Some(y), Some(z)) = (num(2), num(3), num(4)) else {
        eprintln!("Usage: tp <player> <x> <y> <z>");
        return;
    };
    let name = parts[1].to_string();
    let found = server.with_net(|net, world| {
        let idx = net.players.iter().position(|p| p.name == name)?;
        let eid = net.players[idx].eid;
        match world.entity_map.get(&eid) {
            Some(mc_core::entity::Entity::Player(p)) => Some((idx, p.base.yaw, p.living.pitch)),
            _ => None,
        }
    });
    match found {
        Some((idx, yaw, pitch)) => {
            let tick = server.net().ticks;
            server.teleport_player_at(idx, tick, x, y, z, yaw, pitch);
            eprintln!("Teleported {name} to {x}, {y}, {z}");
        }
        None => eprintln!("That player cannot be found"),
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
    save_maps(server, dir);
    let bytes = server.world.level_dat(level);
    // (WorldData save: the previous file becomes level.dat_old)
    let dat = dir.join("level.dat");
    if dat.exists() {
        let _ = std::fs::copy(&dat, dir.join("level.dat_old"));
    }
    if let Err(e) = std::fs::write(&dat, bytes) {
        eprintln!("Saving level.dat failed: {e}");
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
    let mut seed: i64 = 3;
    let mut port: u16 = 25565;
    let mut view = 10;
    let mut max = 20;
    let mut spawn_protection = 16;
    let mut motd = "A Minecraft Server".to_string();
    // loopback by default (no firewall prompt); --host 0.0.0.0 for LAN players
    let mut host = "127.0.0.1".to_string();
    let mut dir = PathBuf::from("world-rs");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().expect("a value after the option");
        match a.as_str() {
            "--seed" => seed = v().parse().expect("a number"),
            "--port" => port = v().parse().expect("a port"),
            "--view" => view = v().parse().expect("a number"),
            "--max" => max = v().parse().expect("a number"),
            "--spawn-protection" => spawn_protection = v().parse().expect("a number"),
            "--motd" => motd = v(),
            "--host" => host = v(),
            "--world" => dir = PathBuf::from(v()),
            other => panic!("unknown option {other}"),
        }
    }
    let dat = std::fs::read(dir.join("level.dat")).ok();
    let old = std::fs::read(dir.join("level.dat_old")).ok();
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1);
    let (mut world, level) = match mc_core::level::load_level(dat.as_deref(), old.as_deref()) {
        LevelLoad::Loaded { data, .. } => {
            eprintln!("Loading {} (seed {})", dir.display(), data.seed);
            let name = data.generator_name.as_ref().map(|s| s.to_string_lossy()).unwrap_or_default();
            let mut world = World::new(true);
            world.seed_unpinned(t);
            world.source = Some(Box::new(mc_core::world::ChunkSource::new(data.seed, generator_type(&name), data.map_features)));
            world.storage = Some(RegionStorage::new(&dir));
            load_villages(&mut world, &dir);
            load_maps(&mut world, &dir);
            world.spawn_point = data.spawn;
            world.time = data.time;
            world.day_time = data.day_time;
            world.weather.rain_time = data.rain_time;
            world.weather.raining = data.raining;
            world.weather.thunder_time = data.thunder_time;
            world.weather.thundering = data.thundering;
            mc_core::server::prepare_spawn_area(&mut world, data.spawn);
            let level = NewLevel {
                seed: data.seed,
                generator_name: if name.is_empty() { "default".into() } else { name },
                generator_options: String::new(),
                game_type: data.game_type,
                map_features: data.map_features,
                spawn: data.spawn,
                level_name: data.level_name.to_string_lossy(),
                hardcore: data.hardcore,
                allow_commands: data.allow_commands,
                last_played: 0,
            };
            (world, level)
        }
        LevelLoad::Crash(e) => panic!("{e}"),
        _ => {
            eprintln!("Preparing the spawn area of a new world in {} (seed {seed}) ...", dir.display());
            let started = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
            let mut world = started.world;
            world.seed_unpinned(t);
            world.storage = Some(RegionStorage::new(&dir));
            let level = NewLevel {
                seed,
                generator_name: "default".into(),
                generator_options: String::new(),
                game_type: 0,
                map_features: true,
                spawn: started.spawn,
                level_name: "world".into(),
                hardcore: false,
                allow_commands: false,
                last_played: 0,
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
    std::fs::create_dir_all(&dir).expect("the world directory");
    save(&mut server, &dir, &level);
    let mut listener = Listener::bind(&host, port, &motd).expect("the port is free");
    eprintln!("Done. Listening on {host}:{port} (type stop or save-all)");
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
        while let Ok(cmd) = rx.try_recv() {
            match cmd.as_str() {
                "stop" => {
                    eprintln!("Stopping the server: saving");
                    save(&mut server, &dir, &level);
                    return;
                }
                "save-all" => {
                    eprintln!("Saving...");
                    save(&mut server, &dir, &level);
                    eprintln!("Saved the world");
                }
                "" => {}
                other if other.starts_with("give ") => give_command(&mut server, other),
                other if other.starts_with("tp ") => tp_command(&mut server, other),
                other if other.starts_with("gamemode ") => gamemode_command(&mut server, other),
                other => eprintln!("Unknown command {other} (stop, save-all, give <player> <id> [count] [damage], tp <player> <x> <y> <z>, gamemode <0|1|2> <player>)"),
            }
        }
        listener.poll(&mut server);
        server.tick();
        listener.poll(&mut server);
        // MinecraftServer.tick: every 900 ticks the worlds are saved
        if server.net().ticks % 900 == 0 {
            save(&mut server, &dir, &level);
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

