//! Crash safety, as `ConnectionListener.tick` and `MinecraftServer.run` do it (docs/REVIEW_2026-10-15.md 3.1), over real
//! loopback sockets (127.0.0.1):
//! - a panic while one player's packet is handled kicks that player with "Internal server error"; the other players and the
//!   server go on;
//! - a panic of the server tick writes `crash-reports/crash-<date>-server.txt`, saves the players and the worlds, and stops
//!   (the real `mc_serve` binary, with its hidden `MC_SERVE_TEST_PANIC_TICK` hook).

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{ClientReply, Key};
use mc_net::packets_gen::{ClientStatus, Handshake};
use mc_net::{In, JString, Out, Packet};
use mc_server::netio::Listener;
use mc_server::Server;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// AES/CFB8/NoPadding with the key as the IV (`EncryptionUtils`), the client's half.
struct Cfb8 {
    cipher: Aes128,
    iv: [u8; 16],
}

impl Cfb8 {
    fn new(key: &[u8]) -> Self {
        let mut iv = [0u8; 16];
        iv.copy_from_slice(key);
        Self { cipher: Aes128::new(GenericArray::from_slice(key)), iv }
    }
    fn keystream(&self) -> u8 {
        let mut blk = GenericArray::clone_from_slice(&self.iv);
        self.cipher.encrypt_block(&mut blk);
        blk[0]
    }
    fn encrypt(&mut self, data: &mut [u8]) {
        for b in data {
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = *b;
        }
    }
    fn decrypt(&mut self, data: &mut [u8]) {
        for b in data {
            let c = *b;
            *b ^= self.keystream();
            self.iv.copy_within(1.., 0);
            self.iv[15] = c;
        }
    }
}

struct Client {
    stream: TcpStream,
    enc: Option<Cfb8>,
    dec: Option<Cfb8>,
    /// Bytes received (decrypted) and not yet looked at.
    inbuf: Vec<u8>,
    /// The server closed the connection.
    closed: bool,
}

impl Client {
    fn connect(port: u16) -> Client {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream.set_nonblocking(true).unwrap();
        stream.set_nodelay(true).unwrap();
        Client { stream, enc: None, dec: None, inbuf: Vec::new(), closed: false }
    }

    fn send(&mut self, id: u8, body: &[u8]) {
        let mut bytes = vec![id];
        bytes.extend_from_slice(body);
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut bytes);
        }
        // (a closed connection is the test's business, not an error of the helper)
        let _ = self.stream.write_all(&bytes);
    }

    fn send_packet(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        p.write(&mut o).expect("the packet encodes");
        let body = o.buf.clone();
        self.send(p.id(), &body);
    }

    fn read_available(&mut self) {
        let mut buf = [0u8; 65536];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    self.closed = true;
                    return;
                }
                Ok(n) => {
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut chunk);
                    }
                    self.inbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    self.closed = true;
                    return;
                }
            }
        }
    }
}

/// The login of `name`: the handshake, the key exchange, `ClientStatus 0`; `step` lets the server run (and the client read).
fn log_in(client: &mut Client, port: u16, name: &str, step: &mut dyn FnMut(&mut Client)) {
    let hs = Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: port.into() };
    client.send_packet(&hs);
    let started = Instant::now();
    let key = loop {
        step(client);
        if client.inbuf.first() == Some(&253) {
            let mut k = Key::default();
            let mut r = In::new(&client.inbuf[1..]);
            if k.read(&mut r).is_ok() {
                break k;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no key from the server");
    };
    client.inbuf.clear();
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().expect("a public key")).expect("a key");
    let secret = [7u8, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    client.send_packet(&reply);
    loop {
        step(client);
        if client.inbuf.first() == Some(&252) && client.inbuf.len() >= 5 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no answer to the key exchange");
    }
    client.inbuf.clear();
    client.enc = Some(Cfb8::new(&secret));
    client.dec = Some(Cfb8::new(&secret));
    client.send_packet(&ClientStatus { status: 0 });
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    l.local_addr().unwrap().port()
}

/// One round of the server loop (`mc_serve`): the sockets, the tick, the sockets again; then the clients read.
fn pump(server: &mut Server, listener: &mut Listener, clients: &mut [&mut Client]) {
    listener.poll(server);
    server.tick();
    listener.poll(server);
    std::thread::sleep(Duration::from_millis(3));
    for c in clients.iter_mut() {
        c.read_available();
    }
}

/// One round of the server loop with one client reading.
fn drive(server: &mut Server, listener: &mut Listener, client: &mut Client) {
    pump(server, listener, &mut [client]);
}

/// The text of a Disconnect packet (id 255: a short length, then UTF-16BE) at the start of `buf`.
fn disconnect_reason(buf: &[u8]) -> Option<String> {
    if buf.first() != Some(&255) || buf.len() < 3 {
        return None;
    }
    let n = u16::from_be_bytes([buf[1], buf[2]]) as usize;
    let units: Vec<u16> = buf.get(3..3 + 2 * n)?.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&units))
}

#[test]
fn a_panic_in_one_players_packet_kicks_that_player_and_the_server_goes_on() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    // (as `mc_serve` runs: the packets go to the sockets)
    server.net().net_mode = true;
    let mut listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    let port = listener.local_port();
    // two players: "bad" sends the packet that panics, "good" does not
    let mut bad = Client::connect(port);
    let mut good = Client::connect(port);
    for (c, name) in [(&mut bad, "bad"), (&mut good, "good")] {
        log_in(c, port, name, &mut |c| drive(&mut server, &mut listener, c));
        // (the other client is not read meanwhile: its bytes wait in the socket)
        let started = Instant::now();
        while !server.net().players.iter().any(|p| p.name == name) {
            drive(&mut server, &mut listener, c);
            assert!(started.elapsed() < Duration::from_secs(60), "{name} did not log in");
        }
    }
    for _ in 0..3 {
        pump(&mut server, &mut listener, &mut [&mut bad, &mut good]);
    }
    assert_eq!(server.net().players.len(), 2);
    let bad_eid = server.net().players.iter().find(|p| p.name == "bad").unwrap().eid;
    bad.inbuf.clear();
    good.inbuf.clear();

    // the hidden hook: handling a SelectSlot (packet 16) panics inside `with_player` (the entity is out of the map)
    server.net().test_panic_packet = Some(16);
    bad.send(16, &2i16.to_be_bytes());
    // "bad" was told why and let go like any disconnect; the connection closed
    let mut kick = vec![255u8];
    let text = "Internal server error";
    kick.extend((text.len() as u16).to_be_bytes());
    kick.extend(text.encode_utf16().flat_map(|u| u.to_be_bytes()));
    // pumped until the kick arrives (with the perf layer the chunk data queued before it takes more rounds), then a few more rounds for
    // anything that would wrongly follow it
    let started = Instant::now();
    let mut rounds = 0;
    while rounds < 6 || !bad.inbuf.windows(kick.len()).any(|w| w == kick.as_slice()) {
        pump(&mut server, &mut listener, &mut [&mut bad, &mut good]);
        rounds += 1;
        if started.elapsed() > Duration::from_secs(60) {
            break;
        }
    }
    for _ in 0..6 {
        pump(&mut server, &mut listener, &mut [&mut bad, &mut good]);
    }
    let at = bad.inbuf.windows(kick.len()).position(|w| w == kick.as_slice());
    assert!(at.is_some(), "the kick packet was sent to the bad player: {} bytes, {:02x?}", bad.inbuf.len(), &bad.inbuf[..bad.inbuf.len().min(80)]);
    assert_eq!(disconnect_reason(&kick).as_deref(), Some(text));
    // nothing follows the kick (`NetworkManager.serverShutdown`): the removal's chunk unloads and the player's own "left the game" are
    // dropped; the original client fails in its world tick on a chat line after the 255 (PT1: a kicked original client crashed)
    assert_eq!(bad.inbuf.len(), at.unwrap() + kick.len(), "bytes after the kick: {:02x?}", &bad.inbuf[at.unwrap() + kick.len()..bad.inbuf.len().min(at.unwrap() + kick.len() + 40)]);
    // (`RemoteConnection.close()`: the socket is closed two seconds after the kick, if the client has not closed it)
    let t = Instant::now();
    while !bad.closed && t.elapsed() < Duration::from_secs(30) {
        pump(&mut server, &mut listener, &mut [&mut bad, &mut good]);
    }
    assert!(bad.closed, "the connection closed");
    let names: Vec<String> = server.net().players.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, vec!["good".to_string()], "only the bad player left");
    assert!(server.net().departed.is_empty(), "the socket layer took the departed player");
    // (removed from the world's players like any disconnect; the entity was put back before that, not lost with the panic)
    assert!(!server.world.player_ids.contains(&bad_eid));
    assert_eq!(server.world.player_ids.len(), 1, "the world has one player");

    // the server goes on: "good" is still served (keep-alives arrive, the ticks run), and the panic does not repeat for it
    server.net().test_panic_packet = None;
    let t0 = server.net().ticks;
    good.inbuf.clear();
    for _ in 0..30 {
        pump(&mut server, &mut listener, &mut [&mut good]);
    }
    assert_eq!(server.net().ticks, t0 + 30);
    assert!(!good.closed, "the other player's connection is open");
    assert!(good.inbuf.contains(&0), "the other player still gets keep-alives (packet 0)");
    // and a new player can join
    let mut late = Client::connect(port);
    log_in(&mut late, port, "late", &mut |c| drive(&mut server, &mut listener, c));
    let t = Instant::now();
    while !server.net().players.iter().any(|p| p.name == "late") {
        pump(&mut server, &mut listener, &mut [&mut late]);
        assert!(t.elapsed() < Duration::from_secs(60), "late did not log in");
    }
}

#[test]
fn with_player_puts_the_entity_back_when_the_closure_panics() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut server = Server::new(started.world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("solo");
    let eid = server.net().players[idx].eid;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        server.with_net(|_net, world| mc_server::handler::with_player(world, eid, |_w, _p| panic!("inside")));
    }));
    assert!(r.is_err());
    // the entity is back in the map, and the Net is back in the world: the server still works
    assert!(server.world.entity_map.contains_key(&eid));
    assert_eq!(server.net().players.len(), 1);
    server.tick();
}

/// Reads the lines of the child's stderr; `wait_for` returns once a line contains the text.
struct Log {
    lines: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Log {
    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }
    fn wait_for(&self, needle: &str, secs: u64) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if self.text().contains(needle) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

#[test]
fn a_panic_of_the_server_tick_writes_a_crash_report_saves_everything_and_stops() {
    let tmp = std::env::temp_dir().join(format!("mc_crash_safety_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let world_dir = tmp.join("world");
    let port = free_port();
    const PANIC_TICK: i32 = 160;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mc_serve"))
        .args(["--world", world_dir.to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--port", &port.to_string(), "--seed", "3", "--view", "3"])
        .env("MC_SERVE_TEST_PANIC_TICK_WITH_PLAYER", PANIC_TICK.to_string())
        .current_dir(&tmp)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("mc_serve starts");
    let stderr = child.stderr.take().unwrap();
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = lines.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            sink.lock().unwrap().push(l);
        }
    });
    let log = Log { lines };
    assert!(log.wait_for("Listening on", 300), "the server did not start:\n{}", log.text());

    // a player joins (the server ticks on its own at 20 Hz; the hook waits for the player, so a slow login on a loaded machine is no race)
    let mut client = Client::connect(port);
    log_in(&mut client, port, "keeper", &mut |c| {
        c.read_available();
        std::thread::sleep(Duration::from_millis(5));
    });
    let t = Instant::now();
    while !log.text().contains("keeper [") {
        client.read_available();
        std::thread::sleep(Duration::from_millis(5));
        assert!(t.elapsed() < Duration::from_secs(60), "keeper did not log in:\n{}", log.text());
    }

    // the tick panics; the server stops by itself
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(t.elapsed() < Duration::from_secs(120), "the server did not stop:\n{}", log.text());
        std::thread::sleep(Duration::from_millis(50));
    };
    std::thread::sleep(Duration::from_millis(200));
    let text = log.text();
    assert!(!status.success(), "a crash is not a clean exit");
    assert!(text.contains("This crash report has been saved to:"), "{text}");
    assert!(text.contains("Saving players and worlds"), "{text}");

    // the crash report: the panic message and a stack trace
    let reports: Vec<_> = std::fs::read_dir(tmp.join("crash-reports")).expect("crash-reports exists").map(|e| e.unwrap().path()).collect();
    assert_eq!(reports.len(), 1, "{reports:?}");
    let name = reports[0].file_name().unwrap().to_string_lossy().to_string();
    assert!(name.starts_with("crash-") && name.ends_with("-server.txt"), "{name}");
    let report = std::fs::read_to_string(&reports[0]).unwrap();
    assert!(report.starts_with("---- Minecraft Crash Report ----"), "{report}");
    assert!(report.contains("Description: Exception in server tick loop"));
    assert!(report.contains("crash-safety test: the tick "), "{report}");
    assert!(report.contains("with a player panics"), "{report}");
    assert!(report.contains("Stacktrace:"));

    // the player and the world were saved after the panic (the startup save wrote the world at time 0)
    assert!(world_dir.join("players").join("keeper.dat").exists(), "the player was saved");
    let dat = std::fs::read(world_dir.join("level.dat")).unwrap();
    match mc_core::level::load_level(Some(&dat), None) {
        mc_core::level::LevelLoad::Loaded { data, .. } => {
            assert!(data.time >= i64::from(PANIC_TICK) - 2, "level.dat was saved after the panic: time {}", data.time);
        }
        _ => panic!("level.dat does not load"),
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

// ---- robustness audit (docs/decisions/pending/channel-audit.md): what a hostile client can no longer do

/// The body of a `PlayerUse` (15) whose item carries `gz` as its NBT.
fn use_packet_with_nbt(gz: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&0i32.to_be_bytes());
    b.push(64);
    b.extend_from_slice(&0i32.to_be_bytes());
    b.push(1);
    b.extend_from_slice(&1i16.to_be_bytes()); // item id
    b.push(1); // count
    b.extend_from_slice(&0i16.to_be_bytes()); // damage
    b.extend_from_slice(&(gz.len() as i16).to_be_bytes());
    b.extend_from_slice(gz);
    b.extend_from_slice(&[8, 8, 8]);
    b
}

/// A root compound holding a list of 2000 lists of END tags, each claiming 16M elements: 5 bytes per list on the wire.
fn nbt_bomb() -> Vec<u8> {
    let mut raw = vec![10u8, 0, 0, 9, 0, 1, b'a', 9];
    raw.extend_from_slice(&2000i32.to_be_bytes());
    for _ in 0..2000 {
        raw.push(0);
        raw.extend_from_slice(&(1i32 << 24).to_be_bytes());
    }
    raw.push(0);
    mc_core::compression::gzip_compress(&raw)
}

fn small_server() -> (Server, Listener, u16) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().net_mode = true;
    let listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    let port = listener.local_port();
    (server, listener, port)
}

/// Logs `name` in and runs the server until the player is in the game.
fn join(server: &mut Server, listener: &mut Listener, port: u16, name: &str) -> Client {
    let mut c = Client::connect(port);
    log_in(&mut c, port, name, &mut |c| drive(server, listener, c));
    let started = Instant::now();
    while !server.net().players.iter().any(|p| p.name == name) {
        drive(server, listener, &mut c);
        assert!(started.elapsed() < Duration::from_secs(60), "{name} did not log in");
    }
    c
}

/// Runs the server until the client was sent a Disconnect, or `secs` pass.
fn wait_disconnect(server: &mut Server, listener: &mut Listener, c: &mut Client, secs: u64) -> Option<String> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(secs) {
        drive(server, listener, c);
        if let Some(r) = disconnect_reason(&c.inbuf) {
            return Some(r);
        }
        if c.closed {
            return None;
        }
    }
    None
}

#[test]
fn an_item_nbt_bomb_before_login_is_a_protocol_error_and_the_server_lives() {
    let (mut server, mut listener, port) = small_server();
    let mut c = Client::connect(port);
    c.send(15, &use_packet_with_nbt(&nbt_bomb()));
    let reason = wait_disconnect(&mut server, &mut listener, &mut c, 30);
    assert_eq!(reason.as_deref(), Some("Protocol error"), "the login state does not parse packet 15");
    // the server goes on
    let t0 = server.net().ticks;
    for _ in 0..5 {
        drive(&mut server, &mut listener, &mut c);
    }
    assert!(server.net().ticks > t0);
}

#[test]
fn an_item_nbt_bomb_from_a_player_closes_that_connection_only() {
    let (mut server, mut listener, port) = small_server();
    let mut bad = join(&mut server, &mut listener, port, "bomber");
    let mut good = join(&mut server, &mut listener, port, "bystander");
    bad.send(15, &use_packet_with_nbt(&nbt_bomb()));
    let started = Instant::now();
    while !bad.closed && started.elapsed() < Duration::from_secs(30) {
        pump(&mut server, &mut listener, &mut [&mut bad, &mut good]);
    }
    assert!(bad.closed, "the bomber's connection was closed (the item NBT is refused)");
    for _ in 0..5 {
        pump(&mut server, &mut listener, &mut [&mut good]);
    }
    let names: Vec<String> = server.net().players.iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, vec!["bystander".to_string()]);
    assert!(!good.closed);
}

#[test]
fn a_login_name_that_is_a_path_is_refused() {
    let (mut server, mut listener, port) = small_server();
    for name in ["../level", "a/b", "a\\b", "a:b", "a|b"] {
        let mut c = Client::connect(port);
        let hs = Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: port.into() };
        c.send_packet(&hs);
        let reason = wait_disconnect(&mut server, &mut listener, &mut c, 30);
        assert_eq!(reason.as_deref(), Some("Invalid username!"), "{name}");
    }
    assert!(server.net().players.is_empty());
    // the names the original accepts still log in
    let _ok = join(&mut server, &mut listener, port, "Steve_1");
    let _ok2 = join(&mut server, &mut listener, port, "a b.c");
}

#[test]
fn a_client_that_floods_packets_faster_than_the_handler_reads_is_kicked_with_overflow() {
    let (mut server, mut listener, port) = small_server();
    let mut c = join(&mut server, &mut listener, port, "flooder");
    // 6000 SelectSlot packets (3 bytes each) in one write: more than the queue holds
    // (`send` writes the first packet's id 16; its short, then 5999 more `id short`)
    let mut bytes = vec![0u8, 2];
    for _ in 1..6000 {
        bytes.extend_from_slice(&[16u8, 0, 2]);
    }
    c.send(16, &bytes);
    let started = Instant::now();
    while server.net().players.iter().any(|p| p.name == "flooder") && started.elapsed() < Duration::from_secs(30) {
        pump(&mut server, &mut listener, &mut [&mut c]);
    }
    assert!(server.net().players.is_empty(), "the flooder was let go");
}

#[test]
fn a_client_that_never_reads_is_let_go_at_the_send_limit() {
    let (mut server, mut listener, port) = small_server();
    let _deaf = join(&mut server, &mut listener, port, "deaf");
    let _other = join(&mut server, &mut listener, port, "listener");
    // far more than the socket buffers take; the client reads nothing
    for _ in 0..40 {
        let p = server.net().players.iter_mut().find(|p| p.name == "deaf").unwrap();
        p.outbox.extend(std::iter::repeat_n(0u8, 2 * 1024 * 1024));
        listener.poll(&mut server);
        server.tick();
        listener.poll(&mut server);
        if !server.net().players.iter().any(|p| p.name == "deaf") {
            break;
        }
    }
    assert!(!server.net().players.iter().any(|p| p.name == "deaf"), "the deaf client was let go (disconnect.overflow)");
    assert!(server.net().players.iter().any(|p| p.name == "listener"), "the other player stays");
}
