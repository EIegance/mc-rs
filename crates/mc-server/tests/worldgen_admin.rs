//! The extension `worldgen`, live mode (WG-B5): the admin socket of a real host, driven by the protocol's own client. The host is `!Send`,
//! so the test thread owns it and pumps `AdminServer::poll` while a scoped thread makes the call.

use mc_core::worldgen_ext::WorldgenConfig;
use mc_server::host::{Host, HostConfig};
use mc_server::worldgen_admin::{AdminServer, MAX_CLIENTS};
use mc_worldgen_config::admin::{AdminClient, AdminInfo, Area, PROTOCOL_VERSION};
use mc_worldgen_config::preset;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wgadmin-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, worldgen: Option<&str>) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: worldgen.map(String::from),
        worldgen_bounds: None,
        content_packs: false,
        ..HostConfig::integrated(dir.join("world"), "wgadmin", 0, 0, dir.to_path_buf())
    }
}

fn open(dir: &Path, worldgen: Option<&str>) -> Host {
    match Host::open(config(dir, worldgen), |_, _| {}) {
        Ok(h) => h,
        Err(e) => panic!("the world should open: {e}"),
    }
}

fn stamp(host: &mut Host, cx: i32, cz: i32) -> Option<String> {
    host.server.world.load_chunk(cx, cz);
    host.server.world.chunk(cx, cz).expect("loaded").gen_stamp.as_ref().map(|s| s.config.clone())
}

/// Runs `f` (a call on the client) on a scoped thread while this thread serves the socket.
fn serve<R: Send>(host: &mut Host, admin: &mut AdminServer, f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|s| {
        let h = s.spawn(f);
        while !h.is_finished() {
            admin.poll(host);
            std::thread::sleep(Duration::from_millis(1));
        }
        h.join().expect("the client thread")
    })
}

fn client(admin: &AdminServer) -> AdminClient {
    AdminClient::connect_with(admin.port(), admin.token(), &[PROTOCOL_VERSION], "test").expect("connects")
}

fn hash(c: &WorldgenConfig) -> String {
    c.content_hash()
}

#[test]
fn the_socket_is_loopback_with_a_token_and_the_file_goes_with_the_server() {
    let tmp = Temp::new("token");
    let mut host = open(&tmp.0, Some("rare-diamonds"));
    let file = AdminInfo::path_in(&tmp.0);
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let info = AdminInfo::read(&file).expect("admin.json is there");
    assert_eq!((info.port, info.token.as_str(), info.protocol), (admin.port(), admin.token(), PROTOCOL_VERSION));
    assert_eq!(info.token.len(), 48, "24 random bytes");
    assert_eq!(AdminInfo::locate(&tmp.0), Some(file.clone()), "found from the server folder");

    // a wrong token, an empty one and a missing hello are refused, and nothing is answered afterwards
    let port = admin.port();
    for token in ["wrong", "", &info.token.to_uppercase(), &format!("{}x", info.token)] {
        let r = serve(&mut host, &mut admin, move || AdminClient::connect_with(port, token, &[PROTOCOL_VERSION], "test").map(|_| ()));
        assert_eq!(r.expect_err("refused").code, "bad_token", "token {token:?}");
    }
    let raw = serve(&mut host, &mut admin, move || {
        use std::io::{BufRead, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(b"{\"id\":1,\"cmd\":\"world_info\"}\n").unwrap();
        let mut line = String::new();
        std::io::BufReader::new(s).read_line(&mut line).unwrap();
        line
    });
    let raw: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!((raw["ok"].as_bool(), raw["code"].as_str()), (Some(false), Some("bad_hello")), "no hello, no service: {raw}");
    assert_eq!(admin.refused(), 5);

    // the right token works, and reads the world
    let mut c = client(&admin);
    let info = serve(&mut host, &mut admin, move || c.world_info().map(|i| (i, c)));
    let (i, _c) = info.expect("world_info");
    assert_eq!((i.seed, i.active, i.versions.len(), i.bounds.min_y, i.bounds.max_y), (4242, 0, 1, 0, 255));
    assert_eq!(i.active_hash, hash(&preset("rare-diamonds").unwrap()));
    assert_eq!(i.versions[0].name, preset("rare-diamonds").unwrap().name);
    assert_eq!(i.previous, None);
    assert!(i.players.is_empty());
    assert!(i.loaded_chunks > 0, "the spawn area is loaded");
    assert_eq!(i.stamps.get(&i.active_hash), Some(&i.loaded_chunks), "every loaded chunk is stamped with the starting version");

    // stopping the server removes the file (and closes connections)
    drop(_c);
    drop(admin);
    assert!(!file.exists(), "admin.json goes with the socket");
    assert!(AdminClient::connect_with(port, "x", &[PROTOCOL_VERSION], "t").is_err(), "the port is closed");
}

/// A refused connection holds no place: the server's thread for it may still be draining the socket (a loaded machine, a client that
/// does not hang up) while the next client connects. Here the refused ones are kept open on purpose, more than [`MAX_CLIENTS`] of them.
#[test]
fn refused_connections_do_not_hold_a_place() {
    use std::io::{BufRead, Write};
    let tmp = Temp::new("refused");
    let _host = open(&tmp.0, Some("vanilla"));
    let admin = AdminServer::start(&tmp.0).unwrap();
    let mut kept = Vec::new();
    for i in 0..=MAX_CLIENTS {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", admin.port())).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        s.write_all(format!("{{\"id\":{i},\"cmd\":\"hello\",\"token\":\"wrong\",\"versions\":[{PROTOCOL_VERSION}],\"app\":\"t\"}}\n").as_bytes()).unwrap();
        let mut line = String::new();
        std::io::BufReader::new(s.try_clone().unwrap()).read_line(&mut line).unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["code"], "bad_token", "refusal {i}: {answer}");
        kept.push(s);
    }
    // all of them are still open; a client with the right token gets in
    let c = AdminClient::connect_with(admin.port(), admin.token(), &[PROTOCOL_VERSION], "test").expect("a place is free");
    assert_eq!(c.hello["ok"], true);
    assert_eq!(admin.refused(), MAX_CLIENTS as u64 + 1);
    drop(kept);
}

#[test]
fn a_protocol_mismatch_is_refused_with_what_the_server_speaks() {
    let tmp = Temp::new("proto");
    let mut host = open(&tmp.0, Some("vanilla"));
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let (port, token) = (admin.port(), admin.token().to_string());
    for versions in [vec![99u32], vec![], vec![0]] {
        let (t, v) = (token.clone(), versions.clone());
        let r = serve(&mut host, &mut admin, move || AdminClient::connect_with(port, &t, &v, "test").map(|_| ()));
        let e = r.expect_err("refused");
        assert_eq!(e.code, "protocol_mismatch", "{versions:?}: {e}");
        assert!(e.message.contains(&format!("[{PROTOCOL_VERSION}]")), "says what the server speaks: {e}");
    }
    // a client that speaks several versions gets the highest both know
    let t = token.clone();
    let c = serve(&mut host, &mut admin, move || AdminClient::connect_with(port, &t, &[0, PROTOCOL_VERSION, 99], "test"));
    let c = c.expect("a common version");
    assert_eq!(c.hello["protocol"], PROTOCOL_VERSION);
    assert_eq!(c.hello["engine"], mc_worldgen_config::ENGINE_VERSION);
}

#[test]
fn publish_and_activate_change_the_stamp_of_new_chunks_only_and_activating_the_previous_is_undo() {
    let tmp = Temp::new("publish");
    let mut host = open(&tmp.0, Some("rare-diamonds"));
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let mut c = client(&admin);
    let rare = preset("rare-diamonds").unwrap();
    let caves = preset("wild-caves").unwrap();
    let (rare_h, caves_h) = (hash(&rare), hash(&caves));

    // a chunk made before anything is published
    assert_eq!(stamp(&mut host, 150, 150), Some(rare_h.clone()));

    // publish stores a version and changes nothing else
    let (p, c1) = serve(&mut host, &mut admin, move || c.publish(&caves).map(|p| (p, c))).expect("published");
    c = c1;
    assert_eq!((p.number, p.hash.as_str(), p.created), (1, caves_h.as_str(), true));
    assert_eq!(stamp(&mut host, 300, 300), Some(rare_h.clone()), "published but not active: still the old config");
    assert_eq!(host.worldgen.as_ref().unwrap().store.versions().len(), 2);
    // publishing the same config again finds the same version
    let caves2 = preset("wild-caves").unwrap();
    let (again, c1) = serve(&mut host, &mut admin, move || c.publish(&caves2).map(|p| (p, c))).unwrap();
    c = c1;
    assert_eq!((again.number, again.created), (1, false));

    // activate: the very next new chunk uses it; the earlier ones keep theirs
    c = serve(&mut host, &mut admin, move || c.activate(1).map(|_| c)).expect("activated");
    assert_eq!(stamp(&mut host, 450, 450), Some(caves_h.clone()));
    assert_eq!(stamp(&mut host, 300, 300), Some(rare_h.clone()), "made before the activation");
    assert_eq!(stamp(&mut host, 150, 150), Some(rare_h.clone()));
    assert_eq!(host.worldgen.as_ref().unwrap().store.active_number(), 1);
    assert_eq!(std::fs::read_to_string(tmp.0.join("world/worldgen/active.txt")).unwrap().trim(), format!("0001-{caves_h}"));

    // world_info says so, with the undo target
    let (info, c1) = serve(&mut host, &mut admin, move || c.world_info().map(|i| (i, c))).unwrap();
    c = c1;
    assert_eq!((info.active, info.previous), (1, Some(0)));
    assert_eq!(info.versions.iter().map(|v| (v.number, v.hash.clone())).collect::<Vec<_>>(), vec![(0, rare_h.clone()), (1, caves_h.clone())]);
    assert!(info.stamps.get(&caves_h).is_some_and(|n| *n >= 1), "counted");
    assert!(info.stamps.contains_key(&rare_h));

    // undo = activate the previous version: new chunks are made with the old config again, the wild-caves one keeps its stamp
    let undo = info.previous.unwrap();
    c = serve(&mut host, &mut admin, move || c.activate(undo).map(|_| c)).unwrap();
    assert_eq!(stamp(&mut host, 600, 600), Some(rare_h.clone()));
    assert_eq!(stamp(&mut host, 450, 450), Some(caves_h.clone()), "kept");
    let (info, c1) = serve(&mut host, &mut admin, move || c.world_info().map(|i| (i, c))).unwrap();
    c = c1;
    assert_eq!((info.active, info.previous), (0, Some(1)), "and undo of the undo");

    // a version that does not exist is refused and nothing changes
    let e = serve(&mut host, &mut admin, move || c.activate(7).map(|_| c)).expect_err("refused");
    assert_eq!(e.code, "no_such_version");
    assert_eq!(host.worldgen.as_ref().unwrap().store.active_number(), 0);

    // a restart keeps the active version (the file was written)
    drop(admin);
    host.save(true);
    drop(host);
    let host = open(&tmp.0, Some("vanilla"));
    assert_eq!(host.worldgen.as_ref().unwrap().store.active_number(), 0);
    assert_eq!(host.worldgen.as_ref().unwrap().store.versions().len(), 2);
}

#[test]
fn an_invalid_config_is_refused_and_nothing_is_stored() {
    let tmp = Temp::new("invalid");
    let mut host = open(&tmp.0, Some("vanilla"));
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let mut c = client(&admin);
    let mut bad = WorldgenConfig::vanilla();
    bad.gen.terrain.sea_level = 9999;
    let e = serve(&mut host, &mut admin, move || c.publish(&bad).map(|_| c)).expect_err("refused");
    assert_eq!(e.code, "invalid_config");
    assert!(e.message.contains("sea_level"), "names the value: {e}");
    assert_eq!(host.worldgen.as_ref().unwrap().store.versions().len(), 1, "nothing stored");

    // not even JSON of the right shape
    let mut c = client(&admin);
    let e = serve(&mut host, &mut admin, move || c.call("publish", json!({"config": [1, 2]})).map(|_| ())).expect_err("refused");
    assert_eq!(e.code, "invalid_config");
    let mut c = client(&admin);
    let e = serve(&mut host, &mut admin, move || c.call("publish", json!({})).map(|_| ())).expect_err("refused");
    assert_eq!(e.code, "bad_request");
    let mut c = client(&admin);
    let e = serve(&mut host, &mut admin, move || c.call("frobnicate", json!({})).map(|_| ())).expect_err("refused");
    assert_eq!(e.code, "unknown_command");
    // the connection survives a refused request
    let mut c = client(&admin);
    let r = serve(&mut host, &mut admin, move || {
        let first = c.call("activate", json!({"version": "x"})).map(|_| ());
        (first, c.world_info())
    });
    assert_eq!(r.0.expect_err("refused").code, "bad_request");
    assert!(r.1.is_ok(), "still served");
    assert_eq!(host.worldgen.as_ref().unwrap().store.versions().len(), 1);
}

#[test]
fn chunks_are_the_real_saved_chunks_with_their_stamps() {
    let tmp = Temp::new("chunks");
    {
        let mut host = open(&tmp.0, Some("rare-diamonds"));
        stamp(&mut host, 150, 150);
        host.save(true);
    }
    // after the restart (150,150) is on disk only; (0,0) is in the spawn area, in memory
    let mut host = open(&tmp.0, Some("rare-diamonds"));
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let mut c = client(&admin);
    let rare_h = hash(&preset("rare-diamonds").unwrap());
    let area = Area { x0: 149, z0: 149, x1: 151, z1: 151 };
    let (frames, c1) = serve(&mut host, &mut admin, move || c.chunks(area).map(|f| (f, c))).expect("chunks");
    c = c1;
    let got: Vec<(i32, i32, &str)> = frames.iter().map(|f| (f.x, f.z, f.source.as_str())).collect();
    assert!(got.contains(&(150, 150, "disk")), "{got:?}");
    assert!(frames.len() < 9, "chunks that exist nowhere are left out: {got:?}");
    let f = frames.iter().find(|f| (f.x, f.z) == (150, 150)).unwrap();
    assert_eq!(f.stamp.as_deref(), Some(rare_h.as_str()));
    let root = mc_core::nbt::read_compressed(&f.gzip_nbt).expect("gzip NBT");
    let level = root.compound.get_compound("Level").expect("a chunk root");
    assert_eq!(level.get_int("xPos"), Some(150));
    assert_eq!(level.get_compound("MCRS.Gen").and_then(|g| g.get_string("Config")).map(|s| s.to_string()), Some(rare_h.clone()));

    // a loaded chunk is sent as a save would write it
    let (lx, lz) = *host.server.world.chunk_map().keys().next().expect("the spawn area is loaded");
    let (frames, c1) = serve(&mut host, &mut admin, move || c.chunks(Area { x0: lx, z0: lz, x1: lx, z1: lz }).map(|f| (f, c))).unwrap();
    c = c1;
    assert_eq!((frames.len(), frames[0].source.as_str()), (1, "memory"));
    assert!(mc_core::nbt::read_compressed(&frames[0].gzip_nbt).is_ok());

    // an empty answer, an inverted area, an area that is too big
    let (frames, c1) = serve(&mut host, &mut admin, move || c.chunks(Area { x0: 5000, z0: 5000, x1: 5001, z1: 5001 }).map(|f| (f, c))).unwrap();
    c = c1;
    assert!(frames.is_empty());
    let (frames, c1) = serve(&mut host, &mut admin, move || c.chunks(Area { x0: 3, z0: 3, x1: 2, z1: 2 }).map(|f| (f, c))).unwrap();
    c = c1;
    assert!(frames.is_empty());
    let e = serve(&mut host, &mut admin, move || c.chunks(Area { x0: 0, z0: 0, x1: 40, z1: 40 }).map(|_| ())).expect_err("too big");
    assert_eq!(e.code, "too_large");
}

#[test]
fn events_report_connections_publishes_activations_and_new_chunks() {
    let tmp = Temp::new("events");
    let mut host = open(&tmp.0, Some("rare-diamonds"));
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    admin.sample_chunks(&host); // the baseline
    let mut c = client(&admin);
    let caves = preset("wild-caves").unwrap();
    let (batch, c1) = serve(&mut host, &mut admin, move || c.events(0).map(|b| (b, c))).unwrap();
    c = c1;
    assert_eq!(batch.events.iter().filter(|e| e["kind"] == "connect").count(), 1);
    let mark = batch.last;
    c = serve(&mut host, &mut admin, move || c.publish(&caves).map(|_| c)).unwrap();
    c = serve(&mut host, &mut admin, move || c.activate(1).map(|_| c)).unwrap();
    stamp(&mut host, 300, 300);
    admin.sample_chunks(&host);
    let (batch, mut c) = serve(&mut host, &mut admin, move || c.events(mark).map(|b| (b, c))).unwrap();
    let kinds: Vec<&str> = batch.events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["publish", "activate", "chunks"], "{:?}", batch.events);
    assert_eq!(batch.events[0]["version"], 1);
    assert_eq!(batch.events[1]["was"], 0);
    assert!(batch.events[2]["loaded"].as_u64().unwrap() > 0);
    assert!(batch.last > mark);
    // asking again from the end gives nothing
    let last = batch.last;
    let (again, _c) = serve(&mut host, &mut admin, move || c.events(last).map(|b| (b, c))).unwrap();
    assert!(again.events.is_empty());
}

#[test]
fn only_a_few_clients_and_a_world_without_the_folder_is_refused() {
    let tmp = Temp::new("few");
    let mut host = open(&tmp.0, None);
    assert!(host.worldgen.is_none());
    let mut admin = AdminServer::start(&tmp.0).unwrap();
    let mut clients: Vec<AdminClient> = (0..MAX_CLIENTS).map(|_| client(&admin)).collect();
    let (port, token) = (admin.port(), admin.token().to_string());
    let extra = serve(&mut host, &mut admin, move || AdminClient::connect_with(port, &token, &[PROTOCOL_VERSION], "x").map(|_| ()));
    assert_eq!(extra.expect_err("one too many").code, "too_many_clients");
    // a world without a worldgen folder answers every command with no_worldgen
    let mut c = clients.pop().unwrap();
    let e = serve(&mut host, &mut admin, move || c.world_info().map(|_| ())).expect_err("refused");
    assert_eq!(e.code, "no_worldgen");
    // a slot is free again after a client leaves
    drop(clients);
    let (port, token) = (admin.port(), admin.token().to_string());
    let mut again = None;
    for _ in 0..50 {
        let t = token.clone();
        let r = serve(&mut host, &mut admin, move || AdminClient::connect_with(port, &t, &[PROTOCOL_VERSION], "x"));
        if let Ok(c) = r {
            again = Some(c);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(again.is_some(), "a slot frees when a client disconnects");
}

/// The real `mc_serve` process with `worldgen=true`: the file appears next to server.properties, the socket answers, the file goes at `stop`.
#[test]
fn the_dedicated_server_opens_the_socket_with_the_extension_on_and_only_then() {
    use std::io::Write;
    let free = || std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    for on in [false, true] {
        let tmp = Temp::new(if on { "bin-on" } else { "bin-off" });
        std::fs::write(
            tmp.0.join("server.properties"),
            format!("online-mode=false\nserver-port={}\nlevel-name=w\nview-distance=3\nworldgen={on}\nworldgen-preset=rare-diamonds\ngenerate-structures=false\n", free()),
        )
        .unwrap();
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mc_serve"))
            .current_dir(&tmp.0)
            .args(["--host", "127.0.0.1", "--seed", "77"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("mc_serve starts");
        let file = AdminInfo::path_in(&tmp.0);
        let started = std::time::Instant::now();
        let world_ready = |t: &Temp| t.0.join("w").join("level.dat").is_file();
        while started.elapsed() < Duration::from_secs(90) && !(if on { file.is_file() } else { world_ready(&tmp) }) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if on {
            let info = AdminInfo::read(&file).expect("admin.json next to server.properties");
            let mut c = AdminClient::connect(&info, "test").expect("connects to the real server");
            let w = c.world_info().expect("world_info");
            assert_eq!((w.seed, w.active, w.versions.len()), (77, 0, 1));
            assert!(AdminClient::connect_with(info.port, "nope", &[PROTOCOL_VERSION], "t").is_err());
            let mut caves = preset("wild-caves").unwrap();
            caves.name = "live".into();
            let p = c.publish(&caves).expect("publish");
            c.activate(p.number).expect("activate");
            assert_eq!(c.world_info().unwrap().active, 1, "the running server switched");
        } else {
            std::thread::sleep(Duration::from_millis(500));
            assert!(!file.exists(), "no socket, no file, with the extension off");
            assert!(!tmp.0.join("worldgen").exists());
        }
        child.stdin.as_mut().unwrap().write_all(b"stop\n").unwrap();
        let stopped = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() && stopped.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if child.try_wait().unwrap().is_none() {
            let _ = child.kill();
            panic!("mc_serve did not stop");
        }
        assert!(!file.exists(), "admin.json is removed when the server stops (on={on})");
    }
}

/// Single-player: the integrated server opens the socket in the world's own `worldgen/` folder, answers between its ticks, and has none without the extension.
#[test]
fn the_integrated_server_opens_the_socket_only_for_a_worldgen_world() {
    use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
    for on in [false, true] {
        let tmp = Temp::new(if on { "sp-on" } else { "sp-off" });
        let cfg = IntegratedConfig::new(config(&tmp.0, on.then_some("rare-diamonds")), "owner");
        let mut server = IntegratedServer::open(cfg, MemoryPipe::new()).expect("the world opens");
        let file = AdminInfo::path_in(&tmp.0.join("world"));
        if !on {
            assert_eq!(server.worldgen_admin_port(), None);
            assert!(!file.exists());
            continue;
        }
        let info = AdminInfo::read(&file).expect("admin.json in the world's worldgen folder");
        assert_eq!(server.worldgen_admin_port(), Some(info.port));
        let result = std::thread::scope(|s| {
            let h = s.spawn(|| {
                let mut c = AdminClient::connect(&info, "test")?;
                let before = c.world_info()?;
                let p = c.publish(&preset("wild-caves").unwrap())?;
                c.activate(p.number)?;
                Ok::<_, mc_worldgen_config::admin::AdminError>((before, c.world_info()?))
            });
            while !h.is_finished() {
                server.step();
                std::thread::sleep(Duration::from_millis(1));
            }
            h.join().unwrap()
        });
        let (before, after) = result.expect("the live calls");
        assert_eq!((before.active, after.active, after.versions.len()), (0, 1, 2));
        drop(server);
        assert!(!file.exists(), "the file goes with the server");
    }
}
