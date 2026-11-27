//! Integrated server, headless (spec slice 2): a scripted client talks to `mc_server::integrated` through the in-memory pipe.
//!
//! 1. The oracle's "dig" scenario - the first player's packets (the golden's `clientpkt` records: a position, digging, arm
//!    swings) - is replayed through the pipe in `step()` mode, and what the pipe delivers is compared tick by tick (id, body
//!    length, hash) with the in-process harness that does the same with `login_at` + `queue_incoming`:
//!    - `the_pipe_gives_the_same_packets_as_the_harness_with_the_login_in_the_connection_phase`: the harness logs in where the
//!      integrated server does (inside the tick, `Server::tick_with`): identical, so the pipe (login request, packet queue,
//!      per-tick flush, split into packets) changes nothing;
//!    - `the_classic_harness_differs_only_by_the_handler_tick_of_the_login_tick`: the harness the oracle tests use (login between
//!      ticks, `tick()`), set up so both have the same world state at the login: identical but for one ordering difference.
//! 2. A threaded smoke test: spawn, login through the pipe, 40 ticks, logout, the save is on disk, the thread joins.

#[allow(dead_code)]
mod common;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::level::NewLevel;
use mc_golden::{load, Record};
use mc_server::host::{Host, HostConfig};
use mc_server::integrated::{split_packets, IntegratedConfig, IntegratedServer, MemoryPipe};
use mc_server::{fnv, Server};
use std::path::{Path, PathBuf};

/// (tick, id, body length, body hash) of a packet.
type Line = (i32, u8, usize, i64);

/// The scenario's length in ticks (counted from the first handler tick after the login).
const TICKS: i32 = 160;

/// The dig world as `common::start_records` makes it, without the login (the tests below log in).
fn world(records: &[Record]) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.random_tick_lcg = common::TICK_LCG;
    world.ambient_sound_cooldown = common::TICK_SOUND_COOLDOWN;
    world.init_weather_and_darkness();
    let warm = records.iter().find(|r| r.op == "circwarm").expect("circwarm").v(0).i();
    for _ in 0..warm {
        world.tick_server();
    }
    world.entity_order.clear();
    world.entity_map.clear();
    world.entity_sections.clear();
    world.item_spawns.clear();
    world.item_serial = 0;
    world.tnt_serial = 0;
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(4242);
    let info = records.iter().find(|r| r.op == "playerinfo").expect("playerinfo");
    world.next_network_id = info.v(0).i();
    world.spawn_animals = false;
    let view = records.iter().find(|r| r.op == "viewdist").map_or(10, |r| r.v(0).i());
    let mut server = Server::new(world, view, 20, 16);
    server.net().keepalive_random = mc_jvm::JavaRandom::new(common::KEEPALIVE_SEED);
    for r in records.iter().filter(|r| r.op == "attrhash") {
        server.net().attr_hashes.insert(r.v(0).i(), (r.v(1).i(), r.v(2).i()));
    }
    let cap = records.iter().find(|r| r.op == "trackcap").expect("trackcap").v(0).i();
    server.net().entity_map.set_table_size(cap as usize);
    server
}

/// What the first player's client sent: (tick since its login, packet).
fn client_packets(records: &[Record]) -> Vec<(i32, Vec<u8>)> {
    records.iter().filter(|r| r.op == "clientpkt").map(|r| (r.v(0).i(), r.bytes(1).to_vec())).collect()
}

fn lines_of(sent: &[mc_server::Sent]) -> Vec<Line> {
    sent.iter().map(|s| (s.tick, s.id, s.len, s.hash)).collect()
}

/// The in-process harness with the login in the tick's connection phase (`tick_with`) at tick `login`: the packets of the
/// script's tick `t` are handled at tick `login - 1 + t` (the script counts from the first tick the player is in).
fn harness_in_phase(records: &[Record], login: i32) -> Vec<Line> {
    let pkts = client_packets(records);
    let mut server = world(records);
    let mut idx = None;
    for t in 1..login + TICKS {
        server.tick_with(|s| {
            if t == login {
                idx = Some(s.login("probe"));
            }
            for (_, b) in pkts.iter().filter(|(pt, _)| login - 1 + *pt == t) {
                s.queue_incoming(idx.expect("logged in"), t, b.clone());
            }
        });
    }
    lines_of(&server.net().players[0].sent.clone())
}

/// The classic harness (`start` + `queue_incoming` + `tick`): `login - 1` empty ticks, the login between ticks (logged at tick
/// `login`), the script's tick `t` handled at tick `login - 1 + t`. Its first handler tick is `login + 1`.
fn harness_classic(records: &[Record], login: i32) -> Vec<Line> {
    let mut server = world(records);
    for _ in 1..=login {
        server.tick();
    }
    let idx = server.login_at("probe", login);
    for (t, b) in client_packets(records) {
        server.queue_incoming(idx, login - 1 + t, b);
    }
    for _ in login + 1..login + TICKS {
        server.tick();
    }
    lines_of(&server.net().players[0].sent.clone())
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-loopback-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parse(chunks: Vec<Vec<u8>>, tick: i32, out: &mut Vec<Line>) {
    let mut buf = chunks.concat();
    let packets = split_packets(&mut buf).expect("whole packets");
    assert!(buf.is_empty(), "the server flushes whole packets");
    for p in packets {
        out.push((tick, p[0], p.len() - 1, fnv(&p[1..])));
    }
}

/// The same world behind the pipe: `login - 1` empty `step()`s, the client asks to log in, then `step()` per tick with the
/// script's packets sent before the tick they are handled in (`login - 1 + t`). The lines are those of ticks `login` on.
fn through_the_pipe(records: &[Record], tmp: &Path, login: i32) -> Vec<Line> {
    let server = world(records);
    let level = NewLevel {
        seed: 3,
        generator_name: "default".into(),
        generator_options: String::new(),
        game_type: 0,
        map_features: true,
        spawn: server.world.spawn_point,
        level_name: "dig".into(),
        hardcore: false,
        allow_commands: false,
        last_played: 0,
        size_on_disk: 0,
    };
    let host = Host { server, worldgen: None, content: None, content_enabled: false, level, world_stamp: false, dir: tmp.join("world"), files: tmp.to_path_buf(), session_token: 0 };
    let pipe = MemoryPipe::new();
    let mut s = IntegratedServer::from_host(host, pipe.clone(), "probe");
    let pkts = client_packets(records);
    let mut lines = Vec::new();
    for t in 1..login + TICKS {
        if t == login {
            pipe.connect("probe");
        }
        for (_, b) in pkts.iter().filter(|(pt, _)| login - 1 + *pt == t) {
            pipe.send(b.clone());
        }
        s.step();
        assert_eq!(s.ticks(), t);
        parse(pipe.recv_all(), t, &mut lines);
    }
    assert!(!pipe.server_closed());
    lines
}

fn first_difference(a: &[Line], b: &[Line]) -> Option<usize> {
    (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))
}

fn show(v: &[Line], from: usize) -> String {
    v.iter().skip(from.saturating_sub(2)).take(8).map(|(t, id, len, h)| format!("t{t} {id}/{len}/{h}")).collect::<Vec<_>>().join("\n  ")
}

#[test]
fn the_pipe_gives_the_same_packets_as_the_harness_with_the_login_in_the_connection_phase() {
    let records = load("worlddig.golden");
    let tmp = Temp::new("same");
    // the login in tick 1 (what a client that logs in at once gets) and in tick 3 (two empty ticks first)
    for login in [1, 3] {
        let want = harness_in_phase(&records, login);
        let have = through_the_pipe(&records, &tmp.0, login);
        if let Some(i) = first_difference(&want, &have) {
            panic!("login {login}: packet #{i} differs\n harness ({}):\n  {}\n pipe ({}):\n  {}", want.len(), show(&want, i), have.len(), show(&have, i));
        }
        assert!(have.iter().any(|l| l.1 == 13) && have.iter().filter(|l| l.1 == 52).count() > 100, "the scenario ran: movement and chunks");
        assert_eq!(have[0].1, 1, "the login packet first");
        eprintln!("integrated loopback (login at tick {login}): {} packets in {TICKS} ticks identical", have.len());
    }
}

#[test]
fn the_classic_harness_differs_only_by_the_handler_tick_of_the_login_tick() {
    // The classic harness logs the player in between two ticks; the integrated server in the connection phase of a tick, where the
    // handlers tick next (`IntegratedConnectionListener.tick`: `createForLogin` ... `onLogin`, then `super.tick()`). With the same
    // world state at the login (`login - 1` empty ticks, then the world phase of the login tick: the same three entities
    // appeared in it, taking the ids the player does not get) the player is in the same state in both. The one ordering
    // difference left: the new handler ticks once in its login tick, so its keep-alive counter is one tick ahead and the
    // keep-alive (id 0, every 21st handler tick) is sent one tick earlier.
    let records = load("worlddig.golden");
    let tmp = Temp::new("classic");
    let login = 2;
    let classic = harness_classic(&records, login);
    let have = through_the_pipe(&records, &tmp.0, login);
    let without_keepalive = |v: &[Line]| v.iter().filter(|l| l.1 != 0).cloned().collect::<Vec<_>>();
    let (a, b) = (without_keepalive(&classic), without_keepalive(&have));
    if let Some(i) = first_difference(&a, &b) {
        panic!("packet #{i} differs\n classic ({}):\n  {}\n pipe ({}):\n  {}", a.len(), show(&a, i), b.len(), show(&b, i));
    }
    let keepalives = |v: &[Line]| v.iter().filter(|l| l.1 == 0).cloned().collect::<Vec<_>>();
    let (ka, kb) = (keepalives(&classic), keepalives(&have));
    assert_eq!(ka.len(), 7);
    assert_eq!(ka.len(), kb.len());
    for (c, p) in ka.iter().zip(&kb) {
        assert_eq!((c.0 - 1, c.1, c.2, c.3), *p, "the pipe's keep-alive comes one tick earlier, with the same id");
    }
    eprintln!("classic harness vs pipe: {} packets, keep-alives one tick earlier ({} of them)", b.len(), kb.len());
}

fn host_config(dir: &Path) -> HostConfig {
    HostConfig {
        clock_seed: None,
        dir: dir.join("world"),
        world_name: "loopback".into(),
        seed: 4242,
        level_type: "default".into(),
        generate_structures: true,
        generator_settings: String::new(),
        game_mode: 0,
        difficulty: 2,
        monsters: false,
        spawn_animals: false,
        pvp: true,
        view_distance: 3,
        simulation_distance: mc_core::world::VANILLA_SIMULATION_DISTANCE,
        monster_spawn_block_light_limit: mc_core::world::VANILLA_MONSTER_SPAWN_BLOCK_LIGHT_LIMIT,
        mob_caps: mc_core::world::MobCaps::VANILLA,
        server_relight: false,
        modern_trapdoors: false,
        craft_shift_grid: true,
        sort_assist: true,
        backports: mc_backports::Backports::none(),
        enderman_griefing: true,
        tick_limit_to_view: true,
        drop_unloaded_ticks: false,
        snow_golem_damage: 0,
        mob_perf: mc_core::world::MobPerf::OFF,
        deep_rules: mc_core::world::DeepRules::OFF,
        announce_achievements: false,
        world_stamp: false,
        stats_survival_only: false,
        entity_net_smooth: false,
        fix_traveller_position: false,
        dry_nether_end: false,
        announce_sleep: false,
        spectator_mode: false,
        ragdoll_physics: false,
        ragdoll_mob_death_odds: 0,
        modern_commands: false,
        enchanting_rework: None,
        mob_difficulty: None,
        breakable_bedrock: None,
        villagers: None,
        worldgen: None,
        worldgen_bounds: None,
        content_packs: false,
        max_players: 8,
        spawn_protection: 16,
        allow_flight: true,
        spawn_npcs: true,
        allow_nether: true,
        hardcore: false,
        files: dir.to_path_buf(),
    }
}

#[test]
fn threaded_server_login_40_ticks_logout_save_join() {
    use std::time::{Duration, Instant};
    let tmp = Temp::new("thread");
    let handle = IntegratedServer::spawn(IntegratedConfig::new(host_config(&tmp.0), "probe"));
    let pipe = handle.pipe.clone();
    let give_up = Instant::now() + Duration::from_secs(120);
    // the client waits for `isLoading()` (the stage shows while the world opens)
    let mut stage = None;
    while !pipe.is_ready() {
        assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
        if let Some(s) = pipe.loading_stage() {
            stage = Some(s);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(stage.as_deref(), Some("menu.loadingLevel"), "the loading stage the client's screen shows while the world opens");
    assert_eq!(pipe.loading_stage(), None);
    pipe.connect("probe");
    // the login sends two time packets, then the syncs of ticks 20 and 40 follow: the 40th tick is over when the fourth has arrived
    let mut buf: Vec<u8> = Vec::new();
    let mut times = 0;
    let mut first = None;
    while times < 4 {
        assert!(Instant::now() < give_up, "only {times} time packets (error {:?})", pipe.error());
        for chunk in pipe.recv_all() {
            buf.extend_from_slice(&chunk);
        }
        for p in split_packets(&mut buf).expect("whole packets") {
            first.get_or_insert(p[0]);
            if p[0] == 4 {
                times += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(first, Some(1), "the login packet came first");
    // Save and Quit: 255 "Quitting", then stop
    let mut out = mc_net::Out::new();
    mc_net::Packet::write(&mc_net::packets_gen::Disconnect { reason: mc_net::JString::from("disconnect.quitting") }, &mut out).unwrap();
    let mut quit = vec![255u8];
    quit.extend_from_slice(&out.buf);
    pipe.send(quit);
    pipe.request_stop();
    pipe.close_client();
    handle.join().expect("the server thread ends cleanly");
    assert!(pipe.is_finished());
    assert!(pipe.error().is_none());
    let world = tmp.0.join("world");
    assert!(world.join("players").join("probe.dat").exists(), "the player's file");
    let bytes = std::fs::read(world.join("level.dat")).expect("level.dat");
    match mc_core::level::load_level(Some(&bytes), None) {
        mc_core::level::LevelLoad::Loaded { data, .. } => assert!(data.time >= 40, "saved after the ticks: time {}", data.time),
        _ => panic!("level.dat does not load"),
    }
}

/// The packets a game connection has no handler for (1, 2, 252, 254 and the server-to-client ids) kick with
/// "Protocol error, unexpected packet" (`handleUnknownPacket`); packet 9 (`handlePlayerRespawn`) does nothing.
#[test]
fn memory_link_packets_without_a_handler_kick_and_respawn_9_is_ignored() {
    use std::time::{Duration, Instant};
    let tmp = Temp::new("unknown");
    let handle = IntegratedServer::spawn(IntegratedConfig::new(host_config(&tmp.0), "probe"));
    let pipe = handle.pipe.clone();
    let give_up = Instant::now() + Duration::from_secs(120);
    while !pipe.is_ready() {
        assert!(Instant::now() < give_up, "the server never became ready (error {:?})", pipe.error());
        std::thread::sleep(Duration::from_millis(2));
    }
    pipe.connect("probe");
    let mut buf: Vec<u8> = Vec::new();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let pump = |buf: &mut Vec<u8>, seen: &mut Vec<Vec<u8>>| {
        for chunk in pipe.recv_all() {
            buf.extend_from_slice(&chunk);
        }
        seen.extend(split_packets(buf).expect("whole packets"));
    };
    while !seen.iter().any(|p| p[0] == 4) {
        assert!(Instant::now() < give_up, "no time packet (error {:?})", pipe.error());
        pump(&mut buf, &mut seen);
        std::thread::sleep(Duration::from_millis(5));
    }
    // packet 9: ignored, the player stays
    let mut out = mc_net::Out::new();
    let respawn = mc_net::packets::PlayerRespawn {
        gameMode: Some(mc_net::packets::GameMode::Survival),
        generatorType: Some(mc_net::packets::GEN_DEFAULT),
        ..Default::default()
    };
    mc_net::Packet::write(&respawn, &mut out).unwrap();
    let mut respawn = vec![9u8];
    respawn.extend_from_slice(&out.buf);
    pipe.send(respawn);
    std::thread::sleep(Duration::from_millis(300));
    pump(&mut buf, &mut seen);
    assert!(!seen.iter().any(|p| p[0] == 255), "packet 9 kicked");
    // packet 254: kicked
    let mut out = mc_net::Out::new();
    let ping = mc_net::packets::PingHost { protocol: 78, address: Some(mc_net::JString::from("localhost")), port: 25565 };
    mc_net::Packet::write(&ping, &mut out).unwrap();
    let mut ping = vec![254u8];
    ping.extend_from_slice(&out.buf);
    pipe.send(ping);
    let kick = loop {
        assert!(Instant::now() < give_up, "no kick (error {:?})", pipe.error());
        pump(&mut buf, &mut seen);
        if let Some(k) = seen.iter().find(|p| p[0] == 255) {
            break k.clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut p = mc_net::packets_gen::Disconnect::default();
    mc_net::Packet::read(&mut p, &mut mc_net::In::new(&kick[1..])).unwrap();
    assert_eq!(p.reason.to_string(), "Protocol error, unexpected packet");
    pipe.request_stop();
    pipe.close_client();
    handle.join().expect("the server thread ends cleanly");
}
