//! ROBUST-NET: what the socket layer does about a connection that misbehaves, over real loopback sockets: a closing connection reads nothing into
//! memory, a second key reply is a protocol error, the per-address limit and the login timeout, and the bound of a player's outbox within a tick.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{ClientReply, Key};
use mc_net::packets_gen::{ChatMessage, ClientStatus, Handshake};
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
    inbuf: Vec<u8>,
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

/// The text of a Disconnect packet (id 255) found anywhere in `buf`'s start.
fn disconnect_reason(buf: &[u8]) -> Option<String> {
    if buf.first() != Some(&255) || buf.len() < 3 {
        return None;
    }
    let n = u16::from_be_bytes([buf[1], buf[2]]) as usize;
    let units: Vec<u16> = buf.get(3..3 + 2 * n)?.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&units))
}

fn new_server() -> (Server, Listener) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().net_mode = true;
    let listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    (server, listener)
}

fn pump(server: &mut Server, listener: &mut Listener, clients: &mut [&mut Client]) {
    listener.poll(server);
    server.tick();
    listener.poll(server);
    std::thread::sleep(Duration::from_millis(3));
    for c in clients.iter_mut() {
        c.read_available();
    }
}

/// The key exchange up to the encryption on, returning the key reply the client sent.
fn exchange(client: &mut Client, port: u16, name: &str, server: &mut Server, listener: &mut Listener) -> ClientReply {
    client.send_packet(&Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: port.into() });
    let started = Instant::now();
    let key = loop {
        pump(server, listener, &mut [client]);
        if client.inbuf.first() == Some(&253) {
            let mut k = Key::default();
            if k.read(&mut In::new(&client.inbuf[1..])).is_ok() {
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
        pump(server, listener, &mut [client]);
        if client.inbuf.first() == Some(&252) && client.inbuf.len() >= 5 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "no answer to the key exchange");
    }
    client.inbuf.clear();
    client.enc = Some(Cfb8::new(&secret));
    client.dec = Some(Cfb8::new(&secret));
    reply
}

fn log_in(client: &mut Client, port: u16, name: &str, server: &mut Server, listener: &mut Listener) {
    exchange(client, port, name, server, listener);
    client.send_packet(&ClientStatus { status: 0 });
    let started = Instant::now();
    while !server.net().players.iter().any(|p| p.name == name) {
        pump(server, listener, &mut [client]);
        assert!(started.elapsed() < Duration::from_secs(60), "{name} did not log in");
    }
}

/// NIO-1: the trace of the inline transport lists what the tick applied, in stream order, with the tick each packet is queued for.
#[test]
fn the_trace_lists_the_applied_packets_in_stream_order() {
    let (mut server, mut listener) = new_server();
    listener.trace = Some(Vec::new());
    let port = listener.local_port();
    let mut c = Client::connect(port);
    log_in(&mut c, port, "tracer", &mut server, &mut listener);
    // three chat lines in one write: framed in one poll, in order, for one tick
    for i in 0..3 {
        c.send_packet(&ChatMessage { message: JString::from(format!("m{i}").as_str()), system: false });
    }
    let n0 = listener.trace.as_ref().unwrap().len();
    let started = Instant::now();
    while listener.trace.as_ref().unwrap().len() < n0 + 3 {
        pump(&mut server, &mut listener, &mut [&mut c]);
        assert!(started.elapsed() < Duration::from_secs(30), "the chat lines were not applied");
    }
    let t = listener.trace.as_ref().unwrap();
    let ids: Vec<u8> = t.iter().map(|r| r.id).collect();
    assert_eq!(&ids[..3], &[2, 252, 205], "the login packets in the order sent");
    assert!(t.iter().all(|r| r.kind == "frame" && r.conn == 0));
    assert!(t.windows(2).all(|w| w[0].poll <= w[1].poll && w[0].tag <= w[1].tag), "polls and tags never go back");
    assert_eq!(&ids[ids.len() - 3..], &[3, 3, 3]);
    let mut hashes: Vec<u64> = t[t.len() - 3..].iter().map(|r| r.hash).collect();
    hashes.dedup();
    assert_eq!(hashes.len(), 3, "three different lines");
}

#[test]
fn a_second_key_reply_is_a_protocol_error() {
    let (mut server, mut listener) = new_server();
    let port = listener.local_port();
    let mut c = Client::connect(port);
    let reply = exchange(&mut c, port, "twice", &mut server, &mut listener);
    // (the secret was answered; another reply would cost two more RSA decryptions)
    c.send_packet(&reply);
    let started = Instant::now();
    while disconnect_reason(&c.inbuf).is_none() && started.elapsed() < Duration::from_secs(30) {
        pump(&mut server, &mut listener, &mut [&mut c]);
    }
    assert_eq!(disconnect_reason(&c.inbuf).as_deref(), Some("Protocol error"), "{:02x?}", &c.inbuf[..c.inbuf.len().min(40)]);
}

#[test]
fn a_closing_connection_reads_nothing_into_memory_and_is_dropped() {
    let (mut server, mut listener) = new_server();
    let port = listener.local_port();
    let mut c = Client::connect(port);
    // an invalid name: "Invalid username!", the connection is closing from then on
    c.send_packet(&Handshake { version: 78, username: JString::from("a/b"), address: JString::from("localhost"), port: port.into() });
    let started = Instant::now();
    while disconnect_reason(&c.inbuf).is_none() {
        pump(&mut server, &mut listener, &mut [&mut c]);
        assert!(started.elapsed() < Duration::from_secs(30), "no kick");
    }
    assert_eq!(disconnect_reason(&c.inbuf).as_deref(), Some("Invalid username!"));
    // the client streams on, as fast as the socket takes it, while the server keeps polling
    let junk = vec![0x55u8; 64 * 1024];
    let mut max_buffered = 0;
    let started = Instant::now();
    while listener.connection_count() > 0 && started.elapsed() < Duration::from_secs(20) {
        for _ in 0..8 {
            if c.stream.write(&junk).is_err() {
                break;
            }
        }
        pump(&mut server, &mut listener, &mut [&mut c]);
        max_buffered = max_buffered.max(listener.read_buffered());
        if c.closed {
            break;
        }
    }
    assert_eq!(max_buffered, 0, "nothing the closing connection receives is kept");
    // (vanilla's `close()`: the socket is closed two seconds after the kick)
    let started = Instant::now();
    while listener.connection_count() > 0 && started.elapsed() < Duration::from_secs(20) {
        pump(&mut server, &mut listener, &mut [&mut c]);
    }
    assert_eq!(listener.connection_count(), 0, "the connection was dropped");
}

#[test]
fn the_connections_of_one_address_are_limited() {
    let (mut server, mut listener) = new_server();
    let port = listener.local_port();
    listener.max_connections_per_ip = 2;
    // (loopback is never limited unless a test says so: a local proxy forwards every player from it)
    let mut free: Vec<Client> = (0..4).map(|_| Client::connect(port)).collect();
    for _ in 0..10 {
        pump(&mut server, &mut listener, &mut []);
    }
    assert_eq!(listener.connection_count(), 4, "loopback is exempt");
    drop(free.drain(..));
    for _ in 0..20 {
        pump(&mut server, &mut listener, &mut []);
    }
    assert_eq!(listener.connection_count(), 0);

    listener.limit_loopback = true;
    let mut a = Client::connect(port);
    let mut b = Client::connect(port);
    for _ in 0..5 {
        pump(&mut server, &mut listener, &mut [&mut a, &mut b]);
    }
    let mut third = Client::connect(port);
    let started = Instant::now();
    while !third.closed && started.elapsed() < Duration::from_secs(10) {
        pump(&mut server, &mut listener, &mut [&mut a, &mut b, &mut third]);
    }
    assert!(third.closed, "the third connection was refused");
    assert_eq!(disconnect_reason(&third.inbuf).as_deref(), Some("Too many connections"));
    assert_eq!(listener.connection_count(), 2, "the two that were there stay");
    // a slot that is freed is usable again
    drop(a);
    for _ in 0..20 {
        pump(&mut server, &mut listener, &mut [&mut b]);
    }
    let mut again = Client::connect(port);
    for _ in 0..10 {
        pump(&mut server, &mut listener, &mut [&mut b, &mut again]);
    }
    assert!(!again.closed && listener.connection_count() == 2);
}

#[test]
fn a_connection_that_does_not_log_in_in_time_is_dropped() {
    let (mut server, mut listener) = new_server();
    let port = listener.local_port();
    listener.login_timeout = Duration::from_millis(300);
    let mut c = Client::connect(port);
    let started = Instant::now();
    while disconnect_reason(&c.inbuf).is_none() && started.elapsed() < Duration::from_secs(20) {
        pump(&mut server, &mut listener, &mut [&mut c]);
    }
    assert_eq!(disconnect_reason(&c.inbuf).as_deref(), Some("Took too long to log in"));
    assert!(started.elapsed() >= Duration::from_millis(300));
    // a player that is in the game is not on the login clock
    let mut p = Client::connect(port);
    listener.login_timeout = Duration::from_secs(30);
    log_in(&mut p, port, "stays", &mut server, &mut listener);
    listener.login_timeout = Duration::from_millis(1);
    for _ in 0..40 {
        pump(&mut server, &mut listener, &mut [&mut p]);
    }
    assert!(server.net().players.iter().any(|q| q.name == "stays"), "logged in is logged in");
}

#[test]
fn an_outbox_that_grows_without_bound_in_one_tick_closes_the_connection() {
    let (mut server, mut listener) = new_server();
    let port = listener.local_port();
    let mut c = Client::connect(port);
    log_in(&mut c, port, "flooded", &mut server, &mut listener);
    for _ in 0..3 {
        pump(&mut server, &mut listener, &mut [&mut c]);
    }
    let idx = server.net().players.iter().position(|p| p.name == "flooded").unwrap();
    let tick = server.net().ticks;
    let big = ChatMessage { message: JString::from("a".repeat(30000).as_str()), system: true };
    let mut sent = 0usize;
    while !server.net().players[idx].send_overflow {
        server.net().send(idx, tick, &big);
        sent += 1;
        assert!(sent < 5000, "the outbox never stopped");
    }
    assert!(server.net().players[idx].outbox.len() <= mc_server::MAX_TICK_OUTBOX, "bounded: {}", server.net().players[idx].outbox.len());
    let started = Instant::now();
    while server.net().players.iter().any(|p| p.name == "flooded") && started.elapsed() < Duration::from_secs(30) {
        listener.poll(&mut server);
    }
    assert!(server.net().players.iter().all(|p| p.name != "flooded"), "disconnect.overflow: the player left");
}
