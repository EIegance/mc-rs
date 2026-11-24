//! NIO-2: the threaded transport (`docs/decisions/pending/net-io-off-tick.md`). Over real loopback sockets: the same scripted clients through the
//! inline and the threaded listener give the same trace (the order-preserving proof, tested), a flooding or a never-reading client does not stall the
//! tick or the other players, a kick's last bytes arrive and the connection closes once, the shutdown reaches every client and ends every I/O thread,
//! the encryption handshake and the `MCRS|Zstd` negotiation work through the writer thread, and many fake clients at once all get through.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{ClientReply, CustomPayload, Key, PingHost};
use mc_net::packets_gen::{ChatMessage, ClientStatus, Handshake};
use mc_net::{In, JString, Out, Packet};
use mc_server::netio::{IoMode, Listener, TraceRow};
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

struct Bot {
    stream: TcpStream,
    enc: Option<Cfb8>,
    dec: Option<Cfb8>,
    inbuf: Vec<u8>,
    closed: bool,
    /// Raw bytes written (what the server's reader must have read before the test polls).
    sent: u64,
    /// The server has let go of this bot's connection (it is no longer in the listener's list).
    gone: bool,
}

impl Bot {
    fn connect(port: u16) -> Bot {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream.set_nonblocking(true).unwrap();
        stream.set_nodelay(true).unwrap();
        Bot { stream, enc: None, dec: None, inbuf: Vec::new(), closed: false, sent: 0, gone: false }
    }

    fn send(&mut self, id: u8, body: &[u8]) {
        let mut bytes = vec![id];
        bytes.extend_from_slice(body);
        self.send_raw(bytes);
    }

    fn send_raw(&mut self, mut bytes: Vec<u8>) {
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut bytes);
        }
        let mut off = 0;
        let started = Instant::now();
        while off < bytes.len() {
            match self.stream.write(&bytes[off..]) {
                Ok(n) => off += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if started.elapsed() > Duration::from_secs(20) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => {
                    self.closed = true;
                    break;
                }
            }
        }
        self.sent += off as u64;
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

    /// The whole server packets in the read buffer, consumed: (id, the bytes after the id).
    fn frames(&mut self) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        while let Some(&id) = self.inbuf.first() {
            let Some(mut p) = mc_net::create(id) else { panic!("server sent the unknown id {id}") };
            let mut r = In::new(&self.inbuf[1..]);
            if p.read(&mut r).is_err() {
                break;
            }
            let used = self.inbuf.len() - r.remaining();
            out.push((id, self.inbuf[1..used].to_vec()));
            self.inbuf.drain(..used);
        }
        out
    }
}

fn reason_of(body: &[u8]) -> String {
    let n = u16::from_be_bytes([body[0], body[1]]) as usize;
    let units: Vec<u16> = body[2..2 + 2 * n].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

fn new_server(mode: IoMode) -> (Server, Listener) {
    new_server_sized(mode, 3, 20)
}

fn new_server_sized(mode: IoMode, view: i32, max_players: i32) -> (Server, Listener) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, view, max_players, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().net_mode = true;
    let listener = Listener::bind_with("127.0.0.1", 0, "test", mode).expect("a loopback port");
    (server, listener)
}

thread_local! {
    /// Set by [`scenario`]: its set-up waits (accept, a bot's answer) take no tick, so the inline and the threaded run spend the same number of ticks
    /// (a tag is a tick number) however the OS schedules the I/O threads.
    static LOCK_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Lock step: the server's readers have read what the bots wrote (threaded; nothing to wait for inline), then one tick with a poll on each side.
fn pump(server: &mut Server, l: &mut Listener, bots: &mut [Bot]) {
    sync(l, bots);
    l.poll(server);
    server.tick();
    sync(l, bots);
    l.poll(server);
    if LOCK_STEP.with(|f| f.get()) {
        // (what the tick answered is on the wire before the bots look: otherwise a writer thread that a loaded machine delayed leaves the answer for
        // the next pump, and the threaded run spends one tick more than the inline one on the same script, which shifts every later tag)
        let started = Instant::now();
        while !l.writers_drained() {
            assert!(started.elapsed() < Duration::from_secs(20), "the writers did not drain");
            std::thread::sleep(Duration::from_micros(200));
        }
    }
    std::thread::sleep(Duration::from_millis(3));
    for b in bots.iter_mut() {
        b.read_available();
    }
}

/// Bots are listed in accept order (the listener's connection order); one the server let go of is marked `gone`.
/// One tick with polls on each side, no waiting for the readers (a test whose bots are not in the listener's order).
fn pump_free(server: &mut Server, l: &mut Listener, bots: &mut [Bot]) {
    l.poll(server);
    server.tick();
    l.poll(server);
    std::thread::sleep(Duration::from_millis(3));
    for b in bots.iter_mut() {
        b.read_available();
    }
}

fn sync(l: &mut Listener, bots: &[Bot]) {
    if l.mode() != IoMode::Threaded {
        return;
    }
    assert!(l.settle(Duration::from_secs(20)), "the readers did not settle");
    let started = Instant::now();
    if LOCK_STEP.with(|f| f.get()) {
        // (the bots are numbered in accept order: bot k is the connection with accept number k, wherever it stands in the list. The list-order walk
        // below is cut short as soon as one connection is reaped, a ping's that closes 2 s after its answer for one, and from then on a burst the bots
        // just wrote can still be on its way to the reader thread when the poll looks: the threaded run applies it one tick later than the inline one)
        for (seq, b) in bots.iter().enumerate() {
            while let Some(n) = l.bytes_read_by_seq(seq) {
                if n >= b.sent || b.closed {
                    break;
                }
                assert!(started.elapsed() < Duration::from_secs(20), "reader {seq} read {n} of {} bytes", b.sent);
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        assert!(l.settle(Duration::from_secs(20)), "the readers did not settle");
        return;
    }
    for (i, b) in bots.iter().filter(|b| !b.gone).enumerate() {
        if l.connection_count() < bots.iter().filter(|b| !b.gone).count() {
            return;
        }
        while l.bytes_read(i) < b.sent && !b.closed {
            assert!(started.elapsed() < Duration::from_secs(20), "reader {i} read {} of {} bytes", l.bytes_read(i), b.sent);
            std::thread::sleep(Duration::from_micros(200));
        }
    }
    assert!(l.settle(Duration::from_secs(20)), "the readers did not settle");
}

fn pump_until(server: &mut Server, l: &mut Listener, bots: &mut [Bot], what: &str, mut done: impl FnMut(&mut Server, &mut Listener, &mut [Bot]) -> bool) {
    let started = Instant::now();
    while !done(server, l, bots) {
        pump(server, l, bots);
        assert!(started.elapsed() < Duration::from_secs(60), "timed out: {what}");
    }
}

/// Connects a bot and pumps until the listener holds it.
fn connect(server: &mut Server, l: &mut Listener, bots: &mut Vec<Bot>) {
    bots.push(Bot::connect(l.local_port()));
    let n = bots.len();
    if LOCK_STEP.with(|f| f.get()) {
        // (the accept thread takes the connection when it is scheduled: wait for it without a tick, or the threaded run ticks more than the inline one)
        let started = Instant::now();
        while l.connection_count() < n {
            assert!(l.settle(Duration::from_secs(20)), "the readers did not settle");
            l.poll(server);
            assert!(started.elapsed() < Duration::from_secs(20), "the connection was not accepted");
            std::thread::sleep(Duration::from_micros(200));
        }
    }
    pump_until(server, l, bots, "accepted", |_, l, _| l.connection_count() >= n);
}

/// The key exchange up to the encryption on; `i` is the bot's index.
fn exchange(server: &mut Server, l: &mut Listener, bots: &mut [Bot], i: usize, name: &str) {
    let port = l.local_port();
    bots[i].send_packet(&Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: port.into() });
    pump_until(server, l, bots, "the key", |_, _, b| b[i].inbuf.first() == Some(&253) && b[i].frames_peek());
    let (_, body) = bots[i].frames().remove(0);
    let mut key = Key::default();
    key.read(&mut In::new(&body)).expect("a key packet");
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().expect("a public key")).expect("a key");
    let secret = [7u8, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    bots[i].send_packet(&reply);
    pump_until(server, l, bots, "the key answer", |_, _, b| b[i].inbuf.first() == Some(&252) && b[i].inbuf.len() >= 5);
    bots[i].inbuf.clear();
    bots[i].enc = Some(Cfb8::new(&secret));
    bots[i].dec = Some(Cfb8::new(&secret));
}

impl Bot {
    /// Whether the read buffer starts with a whole packet.
    fn frames_peek(&self) -> bool {
        let Some(&id) = self.inbuf.first() else { return false };
        let Some(mut p) = mc_net::create(id) else { return false };
        p.read(&mut In::new(&self.inbuf[1..])).is_ok()
    }
}

fn log_in(server: &mut Server, l: &mut Listener, bots: &mut [Bot], i: usize, name: &str) {
    exchange(server, l, bots, i, name);
    bots[i].send_packet(&ClientStatus { status: 0 });
    pump_until(server, l, bots, "login", |s, _, _| s.net().players.iter().any(|p| p.name == name));
}

fn payload(channel: &str, data: Vec<u8>) -> CustomPayload {
    CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }
}

type Row = (usize, &'static str, u8, u64, i32);

/// What the tick applied, without the poll numbers (they are not the same count), and without the hashes of packets that carry randomness (the RSA
/// ciphertexts of the key reply, the keep-alive stamps, the port in the handshake).
fn rows(t: &[TraceRow]) -> Vec<Row> {
    t.iter().map(|r| (r.conn, r.kind, r.id, if matches!(r.id, 0 | 2 | 252) { 0 } else { r.hash }, r.tag)).collect()
}

/// Four scripted bots: A logs in, plays 300 mixed packets in bursts and leaves with a 255; B writes its chat lines one byte at a time; C sends a
/// ping in two pieces; D logs in and then sends a bad packet id. Returns the applied trace and the names in the game at the end.
fn scenario(mode: IoMode) -> (Vec<Row>, Vec<String>) {
    LOCK_STEP.with(|f| f.set(true));
    let (mut server, mut l) = new_server(mode);
    l.trace = Some(Vec::new());
    let mut bots = Vec::new();
    for _ in 0..4 {
        connect(&mut server, &mut l, &mut bots);
    }
    // C: a ping in two pieces (the first bytes, a poll, the rest)
    let mut ping = Out::new();
    PingHost { protocol: 78, address: Some(JString::from("localhost")), port: 25565 }.write(&mut ping).unwrap();
    let mut bytes = vec![254u8];
    bytes.extend_from_slice(&ping.buf);
    let (first, rest) = bytes.split_at(4);
    // (no tick between the pieces: a partial ping that waited 1.5 s of wall clock is framed as it is, "swallowing the failure" like vanilla, and
    // the rest becomes a second event: a tick that a loaded machine stretched past 1.5 s made the two transports disagree; a poll of the first
    // bytes, with the threaded readers synced to them, is all the second piece needs to find them)
    bots[2].send_raw(first.to_vec());
    sync(&mut l, &bots);
    l.poll(&mut server);
    bots[2].send_raw(rest.to_vec());
    pump_until(&mut server, &mut l, &mut bots, "the ping answer", |_, _, b| b[2].inbuf.first() == Some(&255) && b[2].frames_peek());
    let (_, body) = bots[2].frames().remove(0);
    assert!(reason_of(&body).starts_with('\u{a7}'), "the 1.6 ping answer: {:?}", reason_of(&body));
    log_in(&mut server, &mut l, &mut bots, 0, "bot_a");
    log_in(&mut server, &mut l, &mut bots, 1, "bot_b");
    log_in(&mut server, &mut l, &mut bots, 3, "bot_d");
    // A: 300 mixed packets, seven per tick
    for burst in 0..43i32 {
        for k in 0..7 {
            let i = burst * 7 + k;
            match i % 4 {
                // (vanilla kicks a client that chats more than about once a second for spam: a line now and then)
                0 if i % 28 == 0 => bots[0].send_packet(&ChatMessage { message: JString::from(format!("a says {i}").as_str()), system: false }),
                0 => bots[0].send(10, &[1]),
                1 => bots[0].send(10, &[1]),
                2 => {
                    let mut body = Vec::new();
                    for v in [i as f64, 64.0, 65.62, 3.0] {
                        body.extend_from_slice(&v.to_be_bytes());
                    }
                    body.push(1);
                    bots[0].send(11, &body);
                }
                _ => bots[0].send(0, &i.to_be_bytes()),
            }
        }
        // B: a chat line byte by byte (every fifth burst)
        let mut o = Out::new();
        ChatMessage { message: JString::from(format!("b line {burst}").as_str()), system: false }.write(&mut o).unwrap();
        let mut line = vec![3u8];
        line.extend_from_slice(&o.buf);
        if burst % 5 == 0 {
            for byte in line {
                bots[1].send_raw(vec![byte]);
            }
        }
        pump(&mut server, &mut l, &mut bots);
    }
    // D: a packet id nobody has
    bots[3].send_raw(vec![99]);
    pump(&mut server, &mut l, &mut bots);
    bots[3].gone = true;
    // A leaves
    bots[0].send(255, &[0, 0]);
    pump(&mut server, &mut l, &mut bots);
    bots[0].gone = true;
    for _ in 0..3 {
        pump(&mut server, &mut l, &mut bots);
    }
    let mut names: Vec<String> = server.net().players.iter().map(|p| p.name.clone()).collect();
    names.sort();
    (rows(l.trace.as_ref().unwrap()), names)
}

/// The proof of `net-io-off-tick.md`, tested: the same clients give the same tick-observable sequence through both transports.
#[test]
fn inline_and_threaded_apply_the_same_packets_in_the_same_order_with_the_same_tags() {
    let (inline, names_i) = scenario(IoMode::Inline);
    let (threaded, names_t) = scenario(IoMode::Threaded);
    assert!(inline.len() > 300, "the script ran: {} rows", inline.len());
    assert!(inline.iter().any(|r| r.1 == "fail"), "the bad id was applied as a failure");
    for conn in 0..4 {
        let a: Vec<_> = inline.iter().filter(|r| r.0 == conn).collect();
        let b: Vec<_> = threaded.iter().filter(|r| r.0 == conn).collect();
        assert_eq!(a.len(), b.len(), "connection {conn}: the number of applied events");
        assert_eq!(a, b, "connection {conn}");
    }
    assert_eq!(inline, threaded, "the whole trace");
    assert_eq!(names_i, names_t);
    assert_eq!(names_t, vec!["bot_b".to_string()], "A left, D was cut off, only B remains");
}

/// A kick: the reason arrives, the connection closes within two seconds, the player is let go of once.
#[test]
fn a_kick_delivers_its_last_bytes_and_the_connection_closes() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    connect(&mut server, &mut l, &mut bots);
    log_in(&mut server, &mut l, &mut bots, 0, "kicked");
    for _ in 0..3 {
        pump(&mut server, &mut l, &mut bots);
    }
    let conn = server.net().players.iter().find(|p| p.name == "kicked").unwrap().conn;
    server.disconnect_conn(conn, "bye now");
    let started = Instant::now();
    let mut reasons = Vec::new();
    while !bots[0].closed && started.elapsed() < Duration::from_secs(10) {
        pump(&mut server, &mut l, &mut bots);
        for (id, body) in bots[0].frames() {
            if id == 255 {
                reasons.push(reason_of(&body));
            }
        }
    }
    assert_eq!(reasons, vec!["bye now".to_string()], "the kick message, once");
    assert!(bots[0].closed, "the server closed the connection");
    assert!(started.elapsed() < Duration::from_millis(2600), "within about 2 s: {:?}", started.elapsed());
    for _ in 0..30 {
        pump(&mut server, &mut l, &mut bots);
        if l.connection_count() == 0 {
            break;
        }
    }
    assert_eq!(l.connection_count(), 0);
    assert!(server.net().players.is_empty() && server.net().departed.is_empty(), "let go of once, nothing left behind");
}

/// The hardening kicks fire on the same packets as inline: a second key reply, a name with a slash, a play-state packet of the login state.
#[test]
fn the_hardening_kicks_fire_on_the_same_packets() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    for _ in 0..3 {
        connect(&mut server, &mut l, &mut bots);
    }
    // 0: a second key reply
    let port = l.local_port();
    bots[0].send_packet(&Handshake { version: 78, username: JString::from("twice"), address: JString::from("localhost"), port: port.into() });
    pump_until(&mut server, &mut l, &mut bots, "key", |_, _, b| b[0].frames_peek());
    let (_, body) = bots[0].frames().remove(0);
    let mut key = Key::default();
    key.read(&mut In::new(&body)).unwrap();
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().unwrap()).unwrap();
    let secret = [9u8; 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    bots[0].send_packet(&reply);
    pump_until(&mut server, &mut l, &mut bots, "answer", |_, _, b| b[0].inbuf.first() == Some(&252) && b[0].inbuf.len() >= 5);
    bots[0].inbuf.clear();
    bots[0].enc = Some(Cfb8::new(&secret));
    bots[0].dec = Some(Cfb8::new(&secret));
    bots[0].send_packet(&reply);
    // 1: an invalid name
    bots[1].send_packet(&Handshake { version: 78, username: JString::from("a/b"), address: JString::from("localhost"), port: port.into() });
    // 2: a play packet in the login state (the body is not parsed: a malformed one is a "Protocol error", not a read failure)
    bots[2].send(13, &[0xff, 0xff, 0xff]);
    let mut got: [Option<String>; 3] = [None, None, None];
    let started = Instant::now();
    while got.iter().any(|g| g.is_none()) {
        pump(&mut server, &mut l, &mut bots);
        for (i, b) in bots.iter_mut().enumerate() {
            for (id, body) in b.frames() {
                if id == 255 {
                    got[i] = Some(reason_of(&body));
                }
            }
        }
        assert!(started.elapsed() < Duration::from_secs(30), "kicks: {got:?}");
    }
    assert_eq!(got[0].as_deref(), Some("Protocol error"));
    assert_eq!(got[1].as_deref(), Some("Invalid username!"));
    assert_eq!(got[2].as_deref(), Some("Protocol error"));
}

/// One bot floods valid packets as fast as the socket takes them: the tick's polls stay short, the other bot's packets keep their ticks, and the
/// flooder is "disconnect.overflow" as it is inline.
#[test]
fn a_flooding_client_costs_the_tick_nothing_and_is_cut_off() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    l.trace = Some(Vec::new());
    let mut bots = Vec::new();
    connect(&mut server, &mut l, &mut bots);
    connect(&mut server, &mut l, &mut bots);
    log_in(&mut server, &mut l, &mut bots, 0, "flooder");
    log_in(&mut server, &mut l, &mut bots, 1, "probe");
    // the flood: 50 MB of chat lines, written by a thread of its own over a clone of the socket, in the client's encrypted stream
    let mut flood_bot = Bot { stream: bots[0].stream.try_clone().unwrap(), enc: bots[0].enc.take(), dec: None, inbuf: Vec::new(), closed: false, sent: 0, gone: false };
    let line = {
        let mut o = Out::new();
        ChatMessage { message: JString::from("flood flood flood"), system: false }.write(&mut o).unwrap();
        let mut v = vec![3u8];
        v.extend_from_slice(&o.buf);
        v
    };
    let chunk: Vec<u8> = line.iter().cycle().take(line.len() * 1000).copied().collect();
    let flooder = std::thread::spawn(move || {
        let mut sent = 0usize;
        let started = Instant::now();
        while sent < 50 * 1024 * 1024 && !flood_bot.closed && started.elapsed() < Duration::from_secs(20) {
            flood_bot.send_raw(chunk.clone());
            sent += chunk.len();
        }
        sent
    });
    let probe_from = l.trace.as_ref().unwrap().len();
    // every poll's wall time: a poll the flood holds up is slow every time (it reads while data keeps coming), while a loaded machine
    // (a shared CI VM descheduling this thread) stalls a few polls at random: so the check is the 90th percentile, plus a loose ceiling on the worst
    let mut polls: Vec<Duration> = Vec::new();
    let mut probe_sent = 0;
    let started = Instant::now();
    while server.net().players.iter().any(|p| p.name == "flooder") && started.elapsed() < Duration::from_secs(30) {
        bots[1].send_packet(&ChatMessage { message: JString::from(format!("probe {probe_sent}").as_str()), system: false });
        probe_sent += 1;
        let t = Instant::now();
        l.poll(&mut server);
        polls.push(t.elapsed());
        server.tick();
        let t = Instant::now();
        l.poll(&mut server);
        polls.push(t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
        bots[1].read_available();
    }
    let sent = flooder.join().unwrap();
    assert!(server.net().players.iter().all(|p| p.name != "flooder"), "the flooder was cut off (sent {sent} bytes)");
    // the probe is still in, and every line it sent was applied, in order, with a tick that never goes back
    assert!(server.net().players.iter().any(|p| p.name == "probe"));
    for _ in 0..4 {
        pump_free(&mut server, &mut l, &mut bots[1..]);
    }
    let t = l.trace.as_ref().unwrap();
    let probe_rows: Vec<&TraceRow> = t[probe_from..].iter().filter(|r| r.id == 3 && r.hash != 0).collect();
    assert!(probe_rows.len() >= probe_sent as usize, "the probe's lines were applied: {} of {probe_sent}", probe_rows.len());
    assert!(!polls.is_empty());
    polls.sort();
    let (worst, p90) = (*polls.last().unwrap(), polls[polls.len() * 9 / 10]);
    assert!(p90 < Duration::from_millis(100), "polls were held up by the flood: p90 {p90:?}, worst {worst:?} of {} polls", polls.len());
    assert!(worst < Duration::from_secs(2), "a poll was held up by the flood: {worst:?}");
    eprintln!("flood: {sent} bytes sent, worst poll {worst:?}");
}

/// A client that never reads: past 2 MB unwritten it is "disconnect.overflow"; the player who reads is unaffected.
#[test]
fn a_client_that_never_reads_is_cut_off_and_the_others_are_unaffected() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    connect(&mut server, &mut l, &mut bots);
    connect(&mut server, &mut l, &mut bots);
    log_in(&mut server, &mut l, &mut bots, 0, "deaf");
    log_in(&mut server, &mut l, &mut bots, 1, "reader");
    let started = Instant::now();
    let mut handed = 0usize;
    while server.net().players.iter().any(|p| p.name == "deaf") {
        assert!(started.elapsed() < Duration::from_secs(20) && handed < 512 << 20, "never cut off after {handed} bytes: {}", l.debug_state(0));
        if let Some(p) = server.net().players.iter_mut().find(|p| p.name == "deaf") {
            p.outbox.extend_from_slice(&vec![0u8; 1024 * 1024]);
            handed += 1024 * 1024;
        }
        l.flush(&mut server);
        l.poll(&mut server);
        std::thread::sleep(Duration::from_millis(5));
        // the other player is not stalled: it keeps getting its keep-alives and its socket stays readable
        bots[1].read_available();
    }
    // the deaf player was let go of by the tick (lost connection), the reader is still in
    for _ in 0..30 {
        pump_free(&mut server, &mut l, &mut bots[1..]);
        if l.connection_count() == 1 {
            break;
        }
    }
    assert!(server.net().players.iter().any(|p| p.name == "reader"), "the reader stayed");
    assert_eq!(l.connection_count(), 1);
    eprintln!("deaf client cut off after {} MB handed over", handed >> 20);
}

/// Encryption and the zstd negotiation through the threaded writer: a player that registers `MCRS|Zstd` is sent zstd chunk data on the encrypted
/// stream, one that did not is sent zlib.
#[test]
fn the_zstd_registration_and_the_chunk_packets_work_through_the_threaded_writer() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    connect(&mut server, &mut l, &mut bots);
    connect(&mut server, &mut l, &mut bots);
    log_in(&mut server, &mut l, &mut bots, 0, "zs");
    log_in(&mut server, &mut l, &mut bots, 1, "zl");
    bots[0].send_packet(&payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(&[mc_net::zstd_channel::CHANNEL])));
    pump_until(&mut server, &mut l, &mut bots, "registered", |s, _, _| s.net().players.iter().any(|p| p.name == "zs" && p.zstd_wire));
    assert!(!server.net().players.iter().find(|p| p.name == "zl").unwrap().zstd_wire);
    let mut seen = [(0usize, 0usize); 2];
    let started = Instant::now();
    while seen[0].0 == 0 || seen[1].0 + seen[1].1 == 0 {
        pump(&mut server, &mut l, &mut bots);
        for (i, b) in bots.iter_mut().enumerate() {
            for (id, body) in b.frames() {
                if id == 56 {
                    // [n i16][size i32][light bool][compressed data]
                    if mc_core::compression::is_zstd(&body[7..]) {
                        seen[i].0 += 1;
                    } else {
                        seen[i].1 += 1;
                    }
                }
            }
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no chunk packets: {seen:?}");
    }
    // (the chunks sent at the login, before the registration, are zlib for both)
    assert!(seen[0].0 > 0, "the registered player got zstd chunk data: {seen:?}");
    assert!(seen[1].1 > 0 && seen[1].0 == 0, "the other: zlib only: {seen:?}");
}

/// The shutdown: "Server closed" reaches every bot, the threads end within a second.
#[test]
fn the_shutdown_tells_every_client_and_ends_every_thread() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    for i in 0..8 {
        connect(&mut server, &mut l, &mut bots);
        log_in(&mut server, &mut l, &mut bots, i, &format!("b{i}"));
    }
    assert!(l.io_threads() >= 16);
    server.close_connections("Server closed");
    for _ in 0..3 {
        l.poll(&mut server);
        std::thread::sleep(Duration::from_millis(10));
    }
    let t = Instant::now();
    assert!(l.shutdown(Duration::from_millis(1000)), "every I/O thread ended");
    assert!(t.elapsed() < Duration::from_millis(1500), "{:?}", t.elapsed());
    assert_eq!(l.io_threads(), 0);
    let started = Instant::now();
    let mut told = [false; 8];
    while told.iter().any(|t| !t) && started.elapsed() < Duration::from_secs(5) {
        for (i, b) in bots.iter_mut().enumerate() {
            b.read_available();
            for (id, body) in b.frames() {
                if id == 255 && reason_of(&body) == "Server closed" {
                    told[i] = true;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(told.iter().all(|t| *t), "told: {told:?}");
}

/// Audit #6: pending logins are capped per address (loopback only when a test says so), and a client that connects again within the throttle is turned away.
#[test]
fn the_accept_thread_caps_pending_logins_and_throttles_reconnects() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    l.limit_loopback = true;
    l.throttle_ms = 0;
    l.set_pending_caps(64, 4);
    // (the accept thread learns the settings at the next intake)
    assert!(l.settle(Duration::from_secs(5)));
    let mut bots = Vec::new();
    for _ in 0..4 {
        connect(&mut server, &mut l, &mut bots);
    }
    // the fifth pending login of this address is refused
    let mut fifth = Bot::connect(l.local_port());
    let started = Instant::now();
    while !fifth.closed && started.elapsed() < Duration::from_secs(10) {
        pump(&mut server, &mut l, &mut bots);
        fifth.read_available();
    }
    assert!(fifth.closed);
    let f = fifth.frames();
    assert_eq!(f.iter().find(|(id, _)| *id == 255).map(|(_, b)| reason_of(b)).as_deref(), Some("Too many connections"));
    assert_eq!(l.connection_count(), 4);
    // one logs in: its slot is free again
    log_in(&mut server, &mut l, &mut bots, 0, "slot");
    pump(&mut server, &mut l, &mut bots);
    let mut again = Bot::connect(l.local_port());
    for _ in 0..10 {
        pump(&mut server, &mut l, &mut bots);
        again.read_available();
    }
    assert!(!again.closed, "a freed slot is usable");
    // the throttle
    drop(bots);
    drop(again);
    for _ in 0..30 {
        pump(&mut server, &mut l, &mut []);
        if l.connection_count() == 0 {
            break;
        }
    }
    l.throttle_ms = 60_000;
    pump(&mut server, &mut l, &mut []);
    let mut first = Bot::connect(l.local_port());
    let mut second = Bot::connect(l.local_port());
    let started = Instant::now();
    while !second.closed && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
        pump(&mut server, &mut l, &mut []);
        first.read_available();
        second.read_available();
    }
    // (the first connection of the window may itself be the throttled one when a previous accept is still inside it: one of the two is turned away)
    assert!(first.closed || second.closed, "the reconnect inside the throttle was turned away");
}

/// NIO review (MED): the pending-login caps are settings (`max-pending-logins`, `max-pending-per-ip`, 0 = no cap) and both transports apply them.
#[test]
fn the_pending_login_caps_are_settings_both_transports_apply() {
    for mode in [IoMode::Inline, IoMode::Threaded] {
        let (mut server, mut l) = new_server(mode);
        l.limit_loopback = true;
        // per address: two pending logins, the third is turned away
        l.set_pending_caps(100, 2);
        assert!(l.settle(Duration::from_secs(5)));
        let mut bots = Vec::new();
        connect(&mut server, &mut l, &mut bots);
        connect(&mut server, &mut l, &mut bots);
        let refused = |server: &mut Server, l: &mut Listener, bots: &mut Vec<Bot>| {
            let mut extra = Bot::connect(l.local_port());
            let started = Instant::now();
            while !extra.closed && started.elapsed() < Duration::from_secs(10) {
                pump(server, l, bots);
                extra.read_available();
            }
            extra.closed && extra.frames().iter().any(|(id, b)| *id == 255 && reason_of(b) == "Too many connections")
        };
        assert!(refused(&mut server, &mut l, &mut bots), "{mode:?}: the third pending login of one address");
        assert_eq!(l.connection_count(), 2);
        // in all: three pending logins (no per-address cap), the fourth is turned away
        l.set_pending_caps(3, 0);
        assert!(l.settle(Duration::from_secs(5)));
        connect(&mut server, &mut l, &mut bots);
        assert!(refused(&mut server, &mut l, &mut bots), "{mode:?}: the fourth pending login in all");
        assert_eq!(l.connection_count(), 3);
        // a login frees its slot
        log_in(&mut server, &mut l, &mut bots, 0, "slot");
        connect(&mut server, &mut l, &mut bots);
        assert_eq!(l.connection_count(), 4);
        // 0 is no cap at all
        l.set_pending_caps(0, 0);
        assert!(l.settle(Duration::from_secs(5)));
        for _ in 0..4 {
            connect(&mut server, &mut l, &mut bots);
        }
        assert_eq!(l.connection_count(), 8, "{mode:?}");
    }
}

/// Audit 1115 #8: with `cap_loopback_pending` (`server-hardening`) a loopback address is still free of the per-address cap, but its logins in progress count in the total.
#[test]
fn loopback_pending_logins_count_in_the_total_with_hardening() {
    for mode in [IoMode::Inline, IoMode::Threaded] {
        let (mut server, mut l) = new_server(mode);
        l.set_pending_caps(3, 1);
        l.cap_loopback_pending = true;
        pump(&mut server, &mut l, &mut []);
        let mut bots = Vec::new();
        for _ in 0..3 {
            connect(&mut server, &mut l, &mut bots);
        }
        assert_eq!(l.connection_count(), 3, "{mode:?}: loopback is free of the per-address cap");
        let mut extra = Bot::connect(l.local_port());
        let started = Instant::now();
        while !extra.closed && started.elapsed() < Duration::from_secs(10) {
            pump(&mut server, &mut l, &mut bots);
            extra.read_available();
        }
        assert!(extra.closed && extra.frames().iter().any(|(id, b)| *id == 255 && reason_of(b) == "Too many connections"), "{mode:?}: the fourth is turned away");
        assert_eq!(l.connection_count(), 3);
        // off (the default): loopback is not counted at all
        l.cap_loopback_pending = false;
        pump(&mut server, &mut l, &mut []);
        for _ in 0..3 {
            connect(&mut server, &mut l, &mut bots);
        }
        assert_eq!(l.connection_count(), 6, "{mode:?}");
    }
}

/// NIO review (LOW 5): a panic in the accept thread is logged and the thread accepts again (it used to end, and with it every new connection).
#[test]
fn a_panic_in_the_accept_thread_is_survived() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    l.test_panic_accept_thread();
    let mut victim = Bot::connect(l.local_port());
    let started = Instant::now();
    while l.accept_panics() == 0 {
        assert!(started.elapsed() < Duration::from_secs(10), "the accept thread never panicked");
        std::thread::sleep(Duration::from_millis(2));
    }
    // (the connection that was being taken is dropped)
    let t = Instant::now();
    while !victim.closed && t.elapsed() < Duration::from_secs(5) {
        victim.read_available();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(victim.closed);
    let mut bots = Vec::new();
    connect(&mut server, &mut l, &mut bots);
    log_in(&mut server, &mut l, &mut bots, 0, "after");
    assert_eq!(l.accept_panics(), 1);
    assert!(server.net().players.iter().any(|p| p.name == "after"));
}

/// NIO review (LOW 4): a pinger that half-closes right after its request still gets the answer (the end of its stream does not discard what the writer holds).
#[test]
fn a_pinger_that_half_closes_after_its_request_still_gets_the_answer() {
    // (threaded only: the inline transport closes at the end of the stream, in the poll that read the request, as the original does)
    {
        let mode = IoMode::Threaded;
        let (mut server, mut l) = new_server(mode);
        let mut bots = Vec::new();
        connect(&mut server, &mut l, &mut bots);
        let mut ping = Out::new();
        PingHost { protocol: 78, address: Some(JString::from("localhost")), port: 25565 }.write(&mut ping).unwrap();
        let mut bytes = vec![254u8];
        bytes.extend_from_slice(&ping.buf);
        bots[0].send_raw(bytes);
        bots[0].stream.shutdown(std::net::Shutdown::Write).unwrap();
        let started = Instant::now();
        let mut answer = None;
        while answer.is_none() && started.elapsed() < Duration::from_secs(10) {
            pump_free(&mut server, &mut l, &mut bots);
            answer = bots[0].frames().into_iter().find(|(id, _)| *id == 255).map(|(_, b)| reason_of(&b));
        }
        assert!(answer.is_some_and(|a| a.starts_with('\u{a7}')), "{mode:?}: the ping answer arrived");
    }
}

/// NIO review (LOW 8 and the shutdown time): a client that reads nothing does not hold the server's shutdown up (the writers blocked in `write` are woken).
#[test]
fn the_shutdown_does_not_wait_for_a_client_that_reads_nothing() {
    let (mut server, mut l) = new_server(IoMode::Threaded);
    let mut bots = Vec::new();
    for i in 0..3 {
        connect(&mut server, &mut l, &mut bots);
        log_in(&mut server, &mut l, &mut bots, i, &format!("d{i}"));
    }
    // (1.5 MB each: under the 2 MB overflow limit, more than the client reads)
    for p in server.net().players.iter_mut() {
        p.outbox.extend_from_slice(&vec![0u8; 1_500_000]);
    }
    l.flush(&mut server);
    std::thread::sleep(Duration::from_millis(100));
    server.close_connections("Server closed");
    l.poll(&mut server);
    let t = Instant::now();
    assert!(l.shutdown(Duration::from_millis(300)), "every I/O thread ended");
    assert!(t.elapsed() < Duration::from_millis(1500), "{:?}", t.elapsed());
    assert_eq!(l.io_threads(), 0);
}

/// NIO-3: the `network-io-threads` setting picks the transport and `MC_NETIO` overrides it (`Listener::bind`, used by the tests and goldens, stays inline).
#[test]
fn the_setting_chooses_the_transport_and_the_environment_overrides_it() {
    assert_eq!(IoMode::choose(true, None), IoMode::Threaded);
    assert_eq!(IoMode::choose(false, None), IoMode::Inline);
    assert_eq!(IoMode::choose(true, Some("inline")), IoMode::Inline);
    assert_eq!(IoMode::choose(false, Some("Threaded")), IoMode::Threaded);
    assert_eq!(IoMode::choose(true, Some("")), IoMode::Threaded, "an unknown value leaves it to the setting");
    for threads in [false, true] {
        let l = Listener::bind_with("127.0.0.1", 0, "t", IoMode::choose(threads, None)).unwrap();
        assert_eq!(l.mode(), if threads { IoMode::Threaded } else { IoMode::Inline });
    }
}

/// One fake client thread: logs in (the encrypted stream), drains what the server sends, sends a "flying" packet every `pace` (a chat line with every
/// `chat_every`-th: vanilla kicks a client that chats faster than about one line a second for spam), counts itself done, and leaves.
fn fake_client(port: u16, n: usize, iterations: usize, pace: Duration, chat_every: usize, done: std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_nodelay(true).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let name = format!("fake{n}");
    let put = |s: &mut TcpStream, enc: &mut Option<Cfb8>, p: &dyn Packet| {
        let mut o = Out::new();
        p.write(&mut o).unwrap();
        let mut b = vec![p.id()];
        b.extend_from_slice(&o.buf);
        if let Some(e) = enc {
            e.encrypt(&mut b);
        }
        s.write_all(&b).unwrap();
    };
    let mut enc = None;
    put(&mut s, &mut enc, &Handshake { version: 78, username: JString::from(name.as_str()), address: JString::from("localhost"), port: port.into() });
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let key = loop {
        let k = s.read(&mut tmp).expect("read");
        assert!(k > 0, "closed before the key");
        buf.extend_from_slice(&tmp[..k]);
        let mut key = Key::default();
        if buf[0] == 253 && key.read(&mut In::new(&buf[1..])).is_ok() {
            break key;
        }
    };
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().unwrap()).unwrap();
    let secret = [n as u8 + 1; 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    put(&mut s, &mut enc, &reply);
    let mut answered = 0;
    while answered < 5 {
        let k = s.read(&mut tmp).expect("read");
        assert!(k > 0, "closed before the key answer");
        answered += k;
    }
    enc = Some(Cfb8::new(&secret));
    put(&mut s, &mut enc, &ClientStatus { status: 0 });
    // a reader thread drains the server's packets (chunks, the other fake clients' chat)
    let mut rs = s.try_clone().unwrap();
    let got = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let g2 = got.clone();
    let drain = std::thread::spawn(move || {
        let mut tmp = [0u8; 65536];
        loop {
            match rs.read(&mut tmp) {
                Ok(0) | Err(_) => return,
                Ok(_) => g2.store(true, std::sync::atomic::Ordering::Release),
            }
        }
    });
    // (a client plays once the server's login packet came: a play packet in the login state is a "Protocol error")
    let waited = Instant::now();
    while !got.load(std::sync::atomic::Ordering::Acquire) && waited.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    for i in 0..iterations {
        if i % chat_every == 0 {
            put(&mut s, &mut enc, &ChatMessage { message: JString::from(format!("{name} line {i}").as_str()), system: false });
        }
        let mut flying = vec![10u8, 1];
        if let Some(e) = &mut enc {
            e.encrypt(&mut flying);
        }
        s.write_all(&flying).unwrap();
        std::thread::sleep(pace);
    }
    done.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    std::thread::sleep(Duration::from_millis(500));
    let _ = s.shutdown(std::net::Shutdown::Both);
    let _ = drain.join();
}

struct Crowd {
    logged_in: usize,
    chats: usize,
    worst: Duration,
    /// The 99th percentile of the tick+polls durations (NIO-5).
    p99: Duration,
    left: bool,
}

/// `clients` fake clients play against one server in `mode` (the tick every 50 ms, the sockets polled in the wait as `mc_serve` does).
fn run_crowd(mode: IoMode, view: i32, clients: usize, iterations: usize, pace: Duration, chat_every: usize, warm: bool) -> Crowd {
    run_crowd_hooked(mode, view, clients, iterations, pace, chat_every, warm, &mut |_| {})
}

/// [`run_crowd`] with a hook called with `true` when the clients are about to connect (after the warm-up) and with `false` when they have all left (the bench
/// counts instructions in between, not the world generator's).
#[allow(clippy::too_many_arguments)]
fn run_crowd_hooked(mode: IoMode, view: i32, clients: usize, iterations: usize, pace: Duration, chat_every: usize, warm: bool, hook: &mut dyn FnMut(bool)) -> Crowd {
    let (mut server, mut l) = new_server_sized(mode, view, clients as i32 + 10);
    if warm {
        // (the chunks around the spawn are generated before the clients come, so a counted run is the network and the tick, not the world generator)
        let idx = server.login("warm");
        for _ in 0..80 {
            server.tick();
        }
        let conn = server.net().players[idx].conn;
        server.disconnect_conn(conn, "warm");
        for _ in 0..3 {
            server.tick();
        }
    }
    l.trace = Some(Vec::new());
    let port = l.local_port();
    hook(true);
    let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let handles: Vec<_> = (0..clients)
        .map(|n| {
            let done = done.clone();
            std::thread::spawn(move || fake_client(port, n, iterations, pace, chat_every, done))
        })
        .collect();
    let started = Instant::now();
    let mut seen = std::collections::HashSet::new();
    let mut worst = Duration::ZERO;
    let mut durations: Vec<Duration> = Vec::new();
    let tick = Duration::from_millis(50);
    let mut next = Instant::now();
    while (done.load(std::sync::atomic::Ordering::Acquire) < clients || !server.net().players.is_empty()) && started.elapsed() < Duration::from_secs(180) {
        let t = Instant::now();
        l.poll(&mut server);
        server.tick();
        l.poll(&mut server);
        worst = worst.max(t.elapsed());
        durations.push(t.elapsed());
        seen.extend(server.net().players.iter().map(|p| p.name.clone()));
        next += tick;
        l.poll_until(&mut server, next, || {});
    }
    for h in handles {
        h.join().unwrap();
    }
    for _ in 0..20 {
        l.poll(&mut server);
    }
    hook(false);
    let chats = l.trace.as_ref().unwrap().iter().filter(|r| r.kind == "frame" && r.id == 3).count();
    durations.sort();
    let p99 = durations.get(durations.len().saturating_sub(1) * 99 / 100).copied().unwrap_or_default();
    Crowd { logged_in: seen.len(), chats, worst, p99, left: server.net().players.is_empty() }
}

/// Many fake clients at once: every login completes, every chat line is applied once, everybody leaves.
#[test]
fn many_fake_clients_all_get_through() {
    const CLIENTS: usize = 48;
    const ITERATIONS: usize = 200;
    const CHAT_EVERY: usize = 60;
    let c = run_crowd(IoMode::Threaded, 3, CLIENTS, ITERATIONS, Duration::from_millis(15), CHAT_EVERY, false);
    assert_eq!(c.logged_in, CLIENTS, "every fake client logged in");
    assert_eq!(c.chats, CLIENTS * ITERATIONS.div_ceil(CHAT_EVERY), "every chat line was applied once");
    assert!(c.left, "everybody left");
    eprintln!("{CLIENTS} fake clients: worst tick+polls {:?}", c.worst);
}

/// NIO-5, the bench gate: tick-thread instructions (user and kernel), worst tick and p99 tick, inline against threaded (`MC_NETIO_BENCH=1`; needs `sudo -n perf`
/// with a PMU: the `oracle` VM). `MC_NETIO_BENCH_CLIENTS` (default `32`; a list such as `1,8,100` runs each count) fake clients join at view distance 8 and send a
/// packet every 50 ms (a chat line every second) for 15 s; the whole run (logins and their chunk bursts, the chat, the leaving) is counted on the tick thread,
/// interleaved A B A B (`MC_NETIO_BENCH_ROUNDS`, default 2). One `BENCHROW` line per run; `tools/scripts/stress.py --netio` runs this and makes the table.
#[test]
fn bench_tick_thread_instructions_inline_vs_threaded() {
    if std::env::var("MC_NETIO_BENCH").is_err() {
        return;
    }
    let counts: Vec<usize> = std::env::var("MC_NETIO_BENCH_CLIENTS").unwrap_or_else(|_| "32".into()).split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let rounds: usize = std::env::var("MC_NETIO_BENCH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
    let tid = std::fs::read_link("/proc/thread-self").expect("linux").file_name().unwrap().to_string_lossy().to_string();
    for clients in counts {
        for round in 0..rounds {
            for (label, mode) in [("inline", IoMode::Inline), ("threaded", IoMode::Threaded)] {
                // (perf counts the tick thread from the moment the clients connect, after the warm-up that generates the chunks, to the moment they have left)
                let mut perf = None;
                let mut text = String::new();
                let c = run_crowd_hooked(mode, 8, clients, 300, Duration::from_millis(50), 20, true, &mut |start| {
                    if start {
                        perf = Some(
                            std::process::Command::new("sudo")
                                .args(["-n", "perf", "stat", "-x,", "-e", "instructions:u,instructions:k", "-t", &tid])
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::piped())
                                .spawn()
                                .expect("perf"),
                        );
                        std::thread::sleep(Duration::from_millis(500));
                    } else if let Some(p) = perf.take() {
                        let _ = std::process::Command::new("sudo").args(["-n", "pkill", "-INT", "-f", &format!("perf stat -x, -e instructions:u,instructions:k -t {tid}")]).status();
                        text = String::from_utf8_lossy(&p.wait_with_output().expect("perf ends").stderr).to_string();
                    }
                });
                let get = |ev: &str| text.lines().find(|l| l.contains(ev)).and_then(|l| l.split(',').next()).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
                let (u, k) = (get("instructions:u"), get("instructions:k"));
                eprintln!(
                    "BENCHROW clients={clients} round={round} mode={label} user={u} kernel={k} worst_us={} p99_us={} logged_in={} chats={}",
                    c.worst.as_micros(),
                    c.p99.as_micros(),
                    c.logged_in,
                    c.chats
                );
                assert_eq!(c.logged_in, clients);
            }
        }
    }
}
