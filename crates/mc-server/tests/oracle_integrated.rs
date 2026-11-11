//! Differential test: the integrated server's rules against the original `IntegratedServer` (oracle/golden/worldintegrated*.golden,
//! `oracle.IntegratedProbe`, client jar). The probe starts the real `IntegratedServer` on a `Minecraft` made without a constructor,
//! logs a recording `LocalConnection` in through `IntegratedConnectionListener.setConnection` (inside tick 1) and ticks it directly;
//! this test runs the port's `IntegratedServer` in `step()` mode behind the in-memory pipe with the script the golden recorded.
//!
//! - `worldintegrated` (cheats on): the flags (not dedicated, single-player, operator level 4, command blocks, view distance 10, 8
//!   players, the owner an operator, `canLogin` refusing the owner's name), the command registry (no dedicated-only commands,
//!   `publish`), the 204 settings packet's difficulty and `/difficulty` through `setDifficulty` (monsters unless peaceful, animals
//!   always, every dimension), `/seed` `/give` and the refused `/stop`, `/defaultgamemode` (level.dat keeps its GameType), the owner
//!   not held back by "moved too quickly", the pause (saved once, no tick, no packets), level.dat's `Player` tag, and Save and Quit
//!   (`stop()` without a tick, `shutdown()`'s kick and save); every packet of every tick, every entity's and the player's state.
//! - `worldintegratedlocked` (cheats off): the same without operator rights (`/give` refused, `/seed` still allowed) and the quit
//!   packet handled by the next tick (`onDisconnect` of the owner stops the server).
//! - `worldintegratedhard` (hardcore): difficulty 3 whatever the client sends, the login's hardcore flag, and the owner's death
//!   deleting the world (`deleteWorldAndStop`).
//! - `worldintegratedlan`: Open to LAN. `/publish` (the original's own reply text with the port, twice), the Open to LAN screen's click
//!   (`publish(CREATIVE, true)` between two ticks), and what each leaves for the players who join (`published`, the player manager's
//!   default game mode, its `allowCommands`, `isOp`). The sockets are not in the golden (a random port, the multicast): the probe's server
//!   answers a fixed port, the port's `LanHost` is the stub; the metadata of the pinger's datagram and the detector's parsing are the
//!   original's static helpers (`ping` records).
//! - `worldintegratedqueue` (cheats off): the memory connection's packet queue. 2600 steps in one tick: `LocalConnection.tick` reads 2501
//!   (the position after the tick), the other 99 the next tick; the eleventh chat message of a tick kicks the owner ("disconnect.spam"), the
//!   packets behind the kick (a step, two chat messages, another step) are still handled on the removed player (it is saved again with
//!   the last step: players/probe.dat and level.dat's `Player` after the shutdown), `onDisconnect` runs after them and stops the server.
//! - `worldintegratedload`: Save and Quit, then the same world opened again by a second `IntegratedServer` (records with the prefix
//!   `b`): the owner's `Player` tag is read back from level.dat (position, game mode, inventory), not the unsaved manager default.

#[allow(dead_code)]
mod common;

use common::*;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::level::NewLevel;
use mc_core::world::storage::RegionStorage;
use mc_golden::{load, Record};
use mc_server::host::{apply_world_rules, Host, HostConfig};
use mc_server::integrated::{apply_rules, split_packets, IntegratedConfig, IntegratedServer, MemoryPipe};
use mc_server::lan::{get_metadata, parse_motd, parse_port, LanHost};
use mc_server::{fnv, Server};
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-integrated-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn first(records: &[Record], op: &str) -> Record {
    records.iter().find(|r| r.op == op).unwrap_or_else(|| panic!("no {op} record")).clone()
}

/// The first player's state (`pstate`: position, rotation, velocity, fall distance, ground flag, health, food, saturation, exhaustion).
fn compare_pstate(records: &[Record], world: &mc_core::world::World, eid: u64, t: i32, pre: &str) {
    let op = format!("{pre}pstate");
    let Some(s) = records.iter().find(|r| r.op == op && r.v(0).i() == t) else { return };
    let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get(&eid) else { return };
    let have: Vec<u64> = vec![
        p.base.x.to_bits(),
        p.base.y.to_bits(),
        p.base.z.to_bits(),
        p.base.yaw.to_bits() as u64,
        p.living.pitch.to_bits() as u64,
        p.base.velocity_x.to_bits(),
        p.base.velocity_y.to_bits(),
        p.base.velocity_z.to_bits(),
        p.base.fall_distance.to_bits() as u64,
        p.base.on_ground as u64,
        p.living.health.to_bits() as u64,
        p.food_level as u64,
        p.saturation.to_bits() as u64,
        p.exhaustion.to_bits() as u64,
    ];
    let want: Vec<u64> = vec![
        s.v(1).d_bits(),
        s.v(2).d_bits(),
        s.v(3).d_bits(),
        s.v(4).f_bits() as u64,
        s.v(5).f_bits() as u64,
        s.v(7).d_bits(),
        s.v(8).d_bits(),
        s.v(9).d_bits(),
        s.v(10).f_bits() as u64,
        s.v(11).z() as u64,
        s.v(12).f_bits() as u64,
        s.v(13).i() as u64,
        s.v(14).f_bits() as u64,
        s.v(15).f_bits() as u64,
    ];
    let names = ["x", "y", "z", "yaw", "pitch", "vx", "vy", "vz", "fall", "ground", "health", "food", "saturation", "exhaustion"];
    for (k, name) in names.iter().enumerate() {
        assert_eq!(have[k], want[k], "{pre}tick {t}: the player's {name} ({:#x} vs {:#x})", have[k], want[k]);
    }
}

/// The player's save data (`pnbt`: the whole compound, what the next save writes) against the record of tick `t`.
fn compare_pnbt_bytes(records: &[Record], world: &mut mc_core::world::World, eid: u64, t: i32, pre: &str) {
    let op = format!("{pre}psave");
    let Some(r) = records.iter().find(|r| r.op == op && r.v(0).i() == t) else { return };
    let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get(&eid) else { panic!("the player") };
    let n = pnbt_compound(world, p);
    let have = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &n).expect("encodes");
    compare_file(&format!("{pre}tick {t}: the player's save data"), r.bytes(1), Some(have));
    // (writing the data renames the stacks' tags in the original)
    world.touch_player_tags();
}

fn u16s(r: &Record, n: usize) -> String {
    String::from_utf16_lossy(r.units(n))
}

/// `rules i:tick z:dedicated z:singleplayer i:view i:maxPlayers i:opLevel z:cmdBlocks z:pvp z:flight i:levelMode z:opProbe z:opOther`
/// and (diff, monsters, animals) for the overworld, the Nether and the End.
fn compare_rules(r: &Record, srv: &mut Server) {
    let t = r.v(0).i();
    let (mut have, others) = {
        let net = srv.net();
        let others: Vec<(i32, i32, bool, bool)> = net.others.iter().map(|o| (o.world.dimension, o.world.difficulty, o.world.spawn_monsters, o.world.spawn_animals)).collect();
        (
            vec![
                net.dedicated as i32,
                net.singleplayer as i32,
                net.chunk_map.view_distance,
                net.max_players,
                net.op_level,
                net.command_blocks as i32,
                0,
                net.allow_flight as i32,
                net.default_game_mode,
                net.is_op("probe") as i32,
                net.is_op("other") as i32,
            ],
            others,
        )
    };
    let world = &srv.world;
    have[6] = world.pvp as i32;
    let want = [
        r.v(1).z() as i32,
        r.v(2).z() as i32,
        r.v(3).i(),
        r.v(4).i(),
        r.v(5).i(),
        r.v(6).z() as i32,
        r.v(7).z() as i32,
        r.v(8).z() as i32,
        r.v(9).i(),
        r.v(10).z() as i32,
        r.v(11).z() as i32,
    ];
    let names = ["dedicated", "singleplayer", "view distance", "max players", "op level", "command blocks", "pvp", "flight", "level game mode", "isOp(probe)", "isOp(other)"];
    for k in 0..have.len() {
        assert_eq!(have[k], want[k], "{} at {t}: {}", r.op, names[k]);
    }
    let dims = [(0, "overworld"), (-1, "Nether"), (1, "End")];
    for (k, (dim, name)) in dims.iter().enumerate() {
        let (diff, monsters, animals) = if world.dimension == *dim {
            (world.difficulty, world.spawn_monsters, world.spawn_animals)
        } else {
            let o = others.iter().find(|o| o.0 == *dim).expect("the dimension");
            (o.1, o.2, o.3)
        };
        let at = 12 + 3 * k;
        assert_eq!((diff, monsters, animals), (r.v(at).i(), r.v(at + 1).z(), r.v(at + 2).z()), "{} at {t}: {name}'s difficulty and spawn flags", r.op);
    }
}

fn compare_canlogin(records: &[Record], from: usize, pre: &str, srv: &mut Server) {
    let net = srv.net();
    let op = format!("{pre}canlogin");
    for r in records[from..].iter().take_while(|r| r.op == op) {
        let name = u16s(r, 0);
        let want = if r.tokens.len() > 1 && matches!(r.tokens[1], mc_golden::Token::Units(_)) { Some(u16s(r, 1)) } else { None };
        assert_eq!(net.can_login("127.0.0.1", &name), want, "canLogin({name})");
    }
}

/// The level.dat / player file bytes as the probe records them: Data without LastPlayed, UUIDs zeroed, modifiers sorted.
fn level_dat(dir: &std::path::Path) -> Vec<u8> {
    let raw = std::fs::read(dir.join("level.dat")).expect("level.dat");
    let root = mc_core::nbt::read_compressed(&raw).expect("level.dat reads");
    let mut data = root.compound.get_compound("Data").expect("Data").clone();
    data.remove("LastPlayed");
    if let Some(mc_core::nbt::Nbt::Compound(p)) = data.get_mut("Player") {
        mc_core::entity_nbt::zero_uuids(p);
        mc_core::entity_nbt::canonical_modifiers(p);
    }
    mc_core::nbt::write_ref(&mc_jvm::JString::from("Data"), &data).expect("encodes")
}

fn player_dat(dir: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let raw = std::fs::read(dir.join("players").join(format!("{name}.dat"))).ok()?;
    let mut root = mc_core::nbt::read_compressed(&raw).expect("the player file reads");
    mc_core::entity_nbt::zero_uuids(&mut root.compound);
    mc_core::entity_nbt::canonical_modifiers(&mut root.compound);
    Some(mc_core::nbt::write_ref(&mc_jvm::JString::new(), &root.compound).expect("encodes"))
}

/// A file's NBT against the probe's record, with the difference by key when they are not the same bytes.
fn compare_file(what: &str, want: &[u8], have: Option<Vec<u8>>) {
    let Some(have) = have else { panic!("{what}: the port wrote no file") };
    if want == have.as_slice() {
        return;
    }
    let w = mc_core::nbt::read(want).expect("the golden's NBT");
    let h = mc_core::nbt::read(&have).expect("the port's NBT");
    let mut msg = nbt_key_diff(&w.compound, &h.compound);
    if let (Some(mc_core::nbt::Nbt::Compound(wp)), Some(mc_core::nbt::Nbt::Compound(hp))) = (w.compound.get("Player"), h.compound.get("Player")) {
        msg += &format!("Player:\n{}", nbt_key_diff(wp, hp));
    }
    panic!("{what}: the bytes differ (want {} bytes, have {})\n{msg}", want.len(), have.len());
}

/// What the pipe delivered: (tick, id, body length, body hash).
type Line = (i32, u8, usize, i64);

fn drain(pipe: &MemoryPipe, tick: i32, out: &mut Vec<Line>) {
    let mut buf = pipe.recv_all().concat();
    for p in split_packets(&mut buf).expect("whole packets") {
        out.push((tick, p[0], p.len() - 1, fnv(&p[1..])));
    }
    assert!(buf.is_empty(), "the server flushes whole packets");
}

fn compare_sent(records: &[Record], have: &[Line], t: i32, pre: &str) {
    let want = want_for_tag(records, t, &format!("{pre}sent"));
    let mine: Vec<(u8, usize, i64)> = have.iter().filter(|l| l.0 == t).map(|l| (l.1, l.2, l.3)).collect();
    let theirs: Vec<(u8, usize, i64)> = want.iter().map(|w| (w.0, w.1, w.2)).collect();
    if let Some(i) = (0..mine.len().max(theirs.len())).find(|&i| mine.get(i) != theirs.get(i)) {
        let show = |v: &[(u8, usize, i64)], bytes: bool| {
            v.iter()
                .enumerate()
                .skip(i.saturating_sub(2))
                .take(8)
                .map(|(k, (id, len, h))| {
                    let b = if bytes { want.get(k).and_then(|w| w.3.as_ref()).map(|b| format!(" {}", mc_net::hex(b))).unwrap_or_default() } else { String::new() };
                    format!("{id}/{len}/{h}{b}")
                })
                .collect::<Vec<_>>()
                .join("\n  ")
        };
        panic!("{pre}tick {t}: packets differ from #{i}\n want ({}):\n  {}\n have ({}):\n  {}", theirs.len(), show(&theirs, true), mine.len(), show(&mine, false));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Cheats,
    Locked,
    Hard,
    Load,
    Lan,
    Queue,
}

/// The first session: the dig world as `integrated_loopback` builds it (the probe's world: seed 3, warmed up, its entities dropped),
/// configured as `IntegratedServer.init` does, behind the in-memory pipe.
fn first_session(records: &[Record], tmp: &Temp, variant: Variant) -> (IntegratedServer, MemoryPipe) {
    let dir = tmp.0.join("world");
    std::fs::create_dir_all(&dir).unwrap();
    let hard = variant == Variant::Hard;

    // the world: start-up, `IntegratedServer.init`'s settings (the client's difficulty option 2, hardcore from the level), the gamerule
    // level.dat carried, the warm-up the probe does, the entities of generation dropped
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    assert_eq!(world.random.internal_seed(), first(records, "worldrandom").v(0).l(), "World.random after generation");
    // (the world's chunks are saved into its folder: the second session of a "load" run opens them)
    world.storage = Some(RegionStorage::new(&dir));
    let cfg = HostConfig::integrated(dir.clone(), "world", 0, 2, tmp.0.clone());
    apply_world_rules(&mut world, &cfg, hard);
    world.game_rules.set("doMobSpawning", "false");
    world.apply_game_rule("doMobSpawning");
    world.random_tick_lcg = TICK_LCG;
    world.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
    world.init_weather_and_darkness();
    for _ in 0..first(records, "circwarm").v(0).i() {
        world.tick_server();
    }
    assert_eq!(world.random.internal_seed(), first(records, "seedwarm").v(0).l(), "World.random after the warm-up");
    world.entity_order.clear();
    world.entity_map.clear();
    world.entity_sections.clear();
    world.item_spawns.clear();
    world.item_serial = 0;
    world.tnt_serial = 0;
    world.entity_randoms = 0;
    world.math_random = mc_jvm::JavaRandom::new(4242);
    world.next_network_id = first(records, "nextid").v(0).i();
    assert_eq!(first(records, "viewdist").v(0).i(), cfg.view_distance, "the view distance of IntegratedPlayerManager");
    let spawn = world.spawn_point;
    let mut server = Server::new(world, cfg.view_distance, cfg.max_players, cfg.spawn_protection);
    // the Nether and the End (their Randoms are unseeded in the original: nothing here depends on them)
    server.enable_nether(3, 0x4E45_5448, 0x1234_5678, 1234);
    server.enable_end(3, 0x454E_4420, 0x2345_6789, 2345);
    server.with_nether(|w| w.storage = Some(RegionStorage::new(dir.join("DIM-1"))));
    server.with_end(|w| w.storage = Some(RegionStorage::new(dir.join("DIM1"))));
    server.net().keepalive_random = mc_jvm::JavaRandom::new(KEEPALIVE_SEED);
    for r in records.iter().filter(|r| r.op == "attrhash") {
        server.net().attr_hashes.insert(r.v(0).i(), (r.v(1).i(), r.v(2).i()));
    }
    server.net().entity_map.set_table_size(first(records, "trackcap").v(0).i() as usize);
    server.net().allow_flight = cfg.allow_flight;
    server.net().player_dir = Some(dir.join("players"));
    let level = NewLevel {
        seed: 3,
        generator_name: "default".into(),
        generator_options: String::new(),
        game_type: 0,
        map_features: true,
        spawn,
        level_name: "world".into(),
        hardcore: hard,
        allow_commands: variant != Variant::Locked && variant != Variant::Queue,
        last_played: 0,
        size_on_disk: 0,
    };
    server.net().default_game_mode = level.game_type;
    server.net().hardcore = level.hardcore;
    // (the host's open takes the world's session lock; a host built by hand takes it here, or its first save writes a lock nobody owns and the next one aborts)
    let _ = std::fs::create_dir_all(&dir);
    let (_, session_token) = mc_core::session_lock::acquire(&dir);
    let mut host = Host { server, worldgen: None, content: None, content_enabled: false, level, dir: dir.clone(), files: tmp.0.clone(), session_token };
    apply_rules(&mut host, "probe");
    let pipe = MemoryPipe::new();
    let mut s = IntegratedServer::from_host(host, pipe.clone(), "probe");
    if variant == Variant::Lan {
        // (the probe's `publish` has no sockets either: it answers 25999)
        s.host.server.net().lan = Some(std::rc::Rc::new(std::cell::RefCell::new(LanHost::stub("probe - world", 25999))));
    }
    (s, pipe)
}

/// The second session: the world the first one saved, opened as the client does (`IntegratedServer::open`), the probe's pins applied.
fn second_session(records: &[Record], tmp: &Temp) -> (IntegratedServer, MemoryPipe) {
    let dir = tmp.0.join("world");
    let cfg = HostConfig::integrated(dir.clone(), "world", 0, 2, tmp.0.clone());
    let pipe = MemoryPipe::new();
    let mut s = IntegratedServer::open(IntegratedConfig::new(cfg.clone(), "probe"), pipe.clone()).expect("the saved world opens");
    // (`IntegratedServer.init` saves nothing: level.dat is as the first session left it, its `Player` included)
    compare_file("level.dat as the open left it", first(records, "bleveldat0").bytes(0), Some(level_dat(&dir)));
    assert_eq!(first(records, "bviewdist").v(0).i(), cfg.view_distance);
    assert_eq!(first(records, "bloadedents").v(0).i(), s.host.server.world.entity_order.len() as i32, "the entities that came with the chunks");
    assert_eq!(first(records, "bcircwarm").v(0).i(), 0, "a loaded world with scheduled ticks to drain is not set up here");
    {
        let w = &mut s.host.server.world;
        // (World.random is the unseeded `new Random()` of a loaded world: pinned, the oracle's seed)
        w.random.set_seed(first(records, "bworldpin").v(0).l());
        w.random_tick_lcg = TICK_LCG;
        w.ambient_sound_cooldown = TICK_SOUND_COOLDOWN;
        w.init_weather_and_darkness();
        assert_eq!(w.random.internal_seed(), first(records, "bseedwarm").v(0).l(), "World.random at the start of the second session");
        // (the items the chunks brought were pinned as they arrived: the serial goes on from there, as the probe's ItemPinner did)
        w.item_spawns.clear();
        w.entity_randoms = 0;
        w.math_random = mc_jvm::JavaRandom::new(4242);
        w.next_network_id = first(records, "bnextid").v(0).i();
    }
    let net = s.host.server.net();
    net.keepalive_random = mc_jvm::JavaRandom::new(KEEPALIVE_SEED);
    for r in records.iter().filter(|r| r.op == "attrhash") {
        net.attr_hashes.insert(r.v(0).i(), (r.v(1).i(), r.v(2).i()));
    }
    // (a loaded world's tracker has its entities already: the table is the default's 16 buckets, as the probe saw it)
    assert_eq!(first(records, "btrackcap").v(0).i(), 16, "the tracker's table size after the load");
    (s, pipe)
}

/// Runs the client's script (the `clientpkt` / `cpause` / `cstop` records with the prefix `pre`) against the server, comparing the flags,
/// every tick's packets and states and the files. Returns the packets compared and the last tick.
fn drive(s: &mut IntegratedServer, pipe: &MemoryPipe, records: &[Record], pre: &str, file: &str) -> (usize, i32) {
    let op = |name: &str| format!("{pre}{name}");
    let dir = s.host.dir.clone();
    // before the login: the flags, the commands, canLogin
    let at = records.iter().position(|r| r.op == op("rules") && r.v(0).i() == 0).expect("rules at 0");
    compare_rules(&records[at], &mut s.host.server);
    compare_canlogin(records, at + 1, pre, &mut s.host.server);
    if pre.is_empty() {
        let mut want_cmds: Vec<String> = records.iter().filter(|r| r.op == "cmd").map(|r| u16s(r, 0)).collect();
        want_cmds.sort();
        assert_eq!(s.host.server.net().command_names(), want_cmds, "the command registry of an integrated server");
    }

    // the script the probe's client followed
    let script: Vec<(i32, Vec<u8>)> = records.iter().filter(|r| r.op == op("clientpkt")).map(|r| (r.v(0).i(), r.bytes(1).to_vec())).collect();
    let mut sent_script = vec![false; script.len()];
    let pause = records.iter().find(|r| r.op == op("cpause")).map(|r| (r.v(0).i(), r.v(1).i()));
    let stop = records.iter().find(|r| r.op == op("cstop")).map(|r| (r.v(0).i(), r.v(1).i()));
    let orders: Vec<&Record> = records.iter().filter(|r| r.op == op("tickorder")).collect();
    let mut lines: Vec<Line> = Vec::new();
    let mut paused_done = false;
    let mut quitting = false;
    let mut fell = false;
    let mut published = false;
    let mut eid = None;
    pipe.connect("probe");
    let mut total = 0usize;
    loop {
        let done = s.ticks();
        let t = done + 1;
        for (k, (pt, b)) in script.iter().enumerate() {
            if *pt == t && !sent_script[k] {
                pipe.send(b.clone());
                sent_script[k] = true;
            }
        }
        if let Some(r) = records.iter().find(|r| r.op == op("lanpublish") && r.v(0).i() == t) {
            // the Open to LAN screen's click between two ticks: the server thread's next pass answers it, ahead of the pause check
            let want_port = u16s(records.iter().find(|r| r.op == op("lanport") && r.v(0).i() == t).expect("lanport"), 1);
            pipe.publish(r.v(1).i(), r.v(2).z());
            s.serve_publish();
            assert_eq!(pipe.take_publish_result(), Some(Some(want_port)), "publish's answer");
            published = true;
        }
        if let Some(r) = records.iter().find(|r| r.op == op("falldamage") && r.v(0).i() == t) {
            if !fell {
                // between the ticks: a fall hurts a player in its first 60 ticks only on a dedicated server (an integrated one is not)
                fell = true;
                let hurt = s.host.server.damage_player_at(0, t, mc_core::world::mining::PlayerDamage::Fall, 3.0);
                assert_eq!(hurt, r.v(1).z(), "a fall in the spawn protection of an integrated server's player");
            }
        }
        if let (Some((at_tick, steps)), false) = (pause, paused_done) {
            if done == at_tick {
                // the game menu: the client pauses the connection, the server saves once and stops ticking
                paused_done = true;
                pipe.set_paused(true);
                for step in 0..steps {
                    s.step();
                    assert_eq!(s.ticks(), done, "a paused game does not tick");
                    drain(pipe, done, &mut lines);
                    if step == 0 {
                        assert_eq!(s.pause_saves, 1, "the pause saved once");
                        let rec = |name: &str| records.iter().find(|r| r.op == op(name) && r.v(0).i() == done).unwrap_or_else(|| panic!("no {name} at {done}")).clone();
                        compare_file("level.dat after the pause save", rec("leveldat1").bytes(1), Some(level_dat(&dir)));
                        let r = rec("playerdat1");
                        if r.tokens.len() > 1 && matches!(r.tokens[1], mc_golden::Token::Bytes(_)) {
                            compare_file("players/probe.dat after the pause save", r.bytes(1), player_dat(&dir, "probe"));
                        }
                        let rr = records.iter().position(|r| r.op == op("rules") && r.v(0).i() == done).expect("rules at the pause");
                        compare_rules(&records[rr], &mut s.host.server);
                    }
                }
                pipe.set_paused(false);
                assert_eq!(s.pause_saves, 1, "no second pause save");
                continue;
            }
        }
        if let Some((at_tick, kind)) = stop {
            if done == at_tick && !quitting {
                match kind {
                    0 => {
                        // `Minecraft.setWorld(null)`: the quit packet (sent above), the connection stops, the server is told to stop; no tick
                        // handles it
                        pipe.close_client();
                        pipe.request_stop();
                        s.shutdown();
                        drain(pipe, done, &mut lines);
                    }
                    1 => {
                        // the quit packet is handled by the next tick (below): `onDisconnect` of the owner stops the server
                        pipe.close_client();
                        quitting = true;
                    }
                    3 => {
                        // the packets of the next tick end the connection by themselves (a kick, then `onDisconnect`): the client stays
                        quitting = true;
                    }
                    _ => {
                        // the owner died in a hardcore world and clicked "Respawn": the world is deleted
                        let at = records.iter().position(|r| r.op == "worlddeleted").expect("worlddeleted");
                        assert_eq!(!dir.exists(), records[at].v(0).z(), "the world's folder");
                        assert_eq!(pipe.stop_requested(), records[at].v(1).z(), "the server stopped");
                        s.shutdown();
                        drain(pipe, done, &mut lines);
                    }
                }
                if !quitting {
                    break;
                }
            }
        }
        // the ticking chunks' identity hashes of this tick
        let o = orders[(t - 1) as usize];
        s.host.server.world.identity_override = Some((0..(o.tokens.len() - 1) / 3).map(|j| ((o.v(1 + 3 * j).i(), o.v(2 + 3 * j).i()), o.v(3 + 3 * j).i())).collect());
        s.step();
        assert_eq!(s.ticks(), t);
        drain(pipe, t, &mut lines);
        if eid.is_none() {
            eid = s.host.server.net().players.first().map(|p| p.eid);
        }
        {
            let w = &mut s.host.server.world;
            let st = records.iter().find(|r| r.op == op("tickstate") && r.v(0).i() == t).expect("tickstate");
            assert_eq!(w.time, st.v(1).l(), "{pre}tick {t}: world time");
            assert_eq!(w.random.internal_seed(), st.v(2).l(), "{pre}tick {t}: World.random");
            assert_eq!(w.scheduled_ticks().count() as i32, st.v(3).i(), "{pre}tick {t}: pending scheduled ticks");
            assert_eq!(w.random_tick_lcg, st.v(4).i(), "{pre}tick {t}: randomTickLCG");
            compare_estates_op(records, w, t, &op("estate"));
        }
        if let Some(e) = eid {
            if s.host.server.net().players.iter().any(|p| p.eid == e) {
                compare_pstate(records, &s.host.server.world, e, t, pre);
                compare_pnbt_bytes(records, &mut s.host.server.world, e, t, pre);
            } else if records.iter().any(|r| r.op == "queuekick" && r.v(0).i() == t) {
                // (a player kicked in this tick's queue: the packets behind the kick moved the entity the handler kept)
                compare_pstate(records, &s.host.server.world, e, t, pre);
            }
        }
        if let Some(rr) = records.iter().position(|r| r.op == op("rules") && r.v(0).i() == t) {
            compare_rules(&records[rr], &mut s.host.server);
            compare_canlogin(records, rr + 1, pre, &mut s.host.server);
        }
        if let Some(r) = records.iter().find(|r| r.op == op("lan") && r.v(0).i() == t) {
            // what the game keeps for the players who join: published, `PlayerManager.defaultGameMode` (null: -1), `allowCommands`, `isOp(other)`
            let net = s.host.server.net();
            let have = (pipe.is_published() as i32, net.pm_default_game_mode.unwrap_or(-1), net.allow_commands as i32, net.is_op("other") as i32);
            let want = (r.v(1).z() as i32, r.v(2).i(), r.v(3).z() as i32, r.v(4).z() as i32);
            assert_eq!(have, want, "tick {t}: published, the manager's game mode, allowCommands, isOp(other)");
        }
        // (the last tick's packets are compared after the shutdown's)
        let last = stop.map(|(a, k)| if k == 0 { a } else { i32::MAX }).unwrap_or(i32::MAX);
        if t != last {
            compare_sent(records, &lines, t, pre);
        }
        total += want_for_tag(records, t, &op("sent")).len();
        assert!(t < 400, "the script did not end");
        if quitting {
            // the tick that handled the quit packet: the server stopped itself, `shutdown()` follows
            let at = records.iter().position(|r| r.op == op("stopped")).expect("stopped");
            assert_eq!(pipe.stop_requested(), records[at].v(0).z(), "the owner's logout stops the server");
            s.shutdown();
            drain(pipe, t, &mut lines);
            break;
        }
    }
    // the end: the last tick's packets (with what `shutdown()` sent), then the files
    let last_tick = s.ticks();
    compare_sent(records, &lines, last_tick, pre);
    total += want_for_tag(records, last_tick, &op("sent")).len();
    if let Some(r) = records.iter().find(|r| r.op == op("leveldat")) {
        compare_file(&format!("{pre}level.dat after shutdown"), r.bytes(0), Some(level_dat(&dir)));
        let p = records.iter().find(|r| r.op == op("playerdat")).expect("playerdat");
        match p.tokens.first() {
            Some(mc_golden::Token::Bytes(b)) => compare_file(&format!("{pre}players/probe.dat after shutdown"), b, player_dat(&dir, "probe")),
            _ => assert!(player_dat(&dir, "probe").is_none(), "no player file"),
        }
    } else {
        assert!(!dir.exists(), "the world was deleted");
    }
    if let Some(r) = records.iter().rev().find(|r| r.op == op("rules")) {
        compare_rules(r, &mut s.host.server);
    }
    assert_eq!(published, records.iter().any(|r| r.op == op("lanpublish")), "the screen's publish was made");
    eprintln!("{file} ({}): {total} packets in {last_tick} ticks identical", if pre.is_empty() { "first session" } else { "second session" });
    (total, last_tick)
}

fn scenario(file: &str, variant: Variant) {
    let records = load(file);
    let tmp = Temp::new(file);
    let (mut s, pipe) = first_session(&records, &tmp, variant);
    drive(&mut s, &pipe, &records, "", file);
    if variant == Variant::Load {
        drop(s);
        // the saved world: level.dat has the owner's `Player` compound
        let saved = level_dat(&tmp.0.join("world"));
        assert!(mc_core::nbt::read(&saved).unwrap().compound.contains("Player"), "level.dat holds the owner's data");
        // (the owner logs in from level.dat's `Player`, not from its player file: the file is gone before the world is opened again)
        let pf = tmp.0.join("world").join("players").join("probe.dat");
        assert_eq!(pf.exists(), first(&records, "playerfile").v(0).z(), "the player's file after the first session");
        std::fs::remove_file(&pf).unwrap();
        let (mut s2, pipe2) = second_session(&records, &tmp);
        drive(&mut s2, &pipe2, &records, "b", file);
    }
}

#[test]
fn integrated_lan_matches_oracle() {
    scenario("worldintegratedlan.golden", Variant::Lan);
}

/// `LanServerPinger.getMetadata` / `parseMotd` / `parsePort` of the original on the probe's strings: what the pinger sends and what the
/// detector makes of a datagram.
#[test]
fn the_lan_datagram_matches_oracle() {
    let records = load("worldintegratedlan.golden");
    let pings: Vec<&Record> = records.iter().filter(|r| r.op == "ping").collect();
    assert!(pings.len() >= 12, "the probe's ping records");
    for r in pings {
        let metadata = u16s(r, 0);
        assert_eq!(parse_motd(&metadata), u16s(r, 1), "parseMotd({metadata:?})");
        let want = if matches!(r.tokens[2], mc_golden::Token::Units(_)) { Some(u16s(r, 2)) } else { None };
        assert_eq!(parse_port(&metadata), want, "parsePort({metadata:?})");
    }
    let first = records.iter().find(|r| r.op == "ping").unwrap();
    assert_eq!(get_metadata("probe - world", "25999"), u16s(first, 0), "getMetadata(motd, port)");
    let second = records.iter().filter(|r| r.op == "ping").nth(1).unwrap();
    assert_eq!(get_metadata("", ""), u16s(second, 0));
}

#[test]
fn integrated_with_cheats_matches_oracle() {
    scenario("worldintegrated.golden", Variant::Cheats);
}

#[test]
fn integrated_without_cheats_matches_oracle() {
    scenario("worldintegratedlocked.golden", Variant::Locked);
}

#[test]
fn integrated_packet_queue_and_kick_match_oracle() {
    scenario("worldintegratedqueue.golden", Variant::Queue);
}

#[test]
fn integrated_hardcore_matches_oracle() {
    scenario("worldintegratedhard.golden", Variant::Hard);
}

#[test]
fn integrated_world_saved_and_opened_again_matches_oracle() {
    scenario("worldintegratedload.golden", Variant::Load);
}
