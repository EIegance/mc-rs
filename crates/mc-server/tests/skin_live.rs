//! K1 live: the `MCRS|Skin` extension over real loopback sockets (127.0.0.1), with the encrypted login of a real client.
//! - in-process (the `mc_serve` loop: `Listener::poll`, `Server::tick`): client A registers the channel and uploads its skin, client B
//!   registers later and is sent A's skin, then uploads its own, which A receives; client V (vanilla: it never registers) is sent
//!   nothing; the bytes that arrive are the uploaded sheet.
//! - the real `mc_serve` binary: the same, and with `share-skins=false` in its `server.properties` nothing is relayed.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{ClientReply, CustomPayload, Key};
use mc_net::packets_gen::{ClientStatus, Handshake};
use mc_net::skin_channel as ch;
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

fn sheet(first: u8) -> Vec<u8> {
    let mut s: Vec<u8> = (0..ch::SHEET_BYTES).map(|i| (i % 251) as u8).collect();
    s[0] = first;
    s
}

fn send_payload(c: &mut Client, channel: &str, data: Vec<u8>) {
    // (a client of our protocol says its compat before its REGISTER: the listener kicks one that does not)
    if channel == "REGISTER" && mc_net::compat_channel::registers_ours(&data) {
        let compat = mc_net::compat_channel::encode(mc_update::COMPAT);
        c.send_packet(&CustomPayload { channel: JString::from(mc_net::compat_channel::CHANNEL), size: compat.len() as i32, data: Some(compat) });
    }
    c.send_packet(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) });
}

/// The relayed skins in the bytes a client received: (player, sheet). The packet is found by its head - id 250, the channel's UTF-16
/// string - and its length, so the rest of the stream (chunks, entities ...) need not be parsed.
fn skins_in(buf: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut head = vec![250u8];
    head.extend((ch::CHANNEL.len() as u16).to_be_bytes());
    head.extend(ch::CHANNEL.encode_utf16().flat_map(|u| u.to_be_bytes()));
    let mut out = Vec::new();
    let mut at = 0;
    while at + head.len() + 2 <= buf.len() {
        if buf[at..].starts_with(&head) {
            let n = u16::from_be_bytes([buf[at + head.len()], buf[at + head.len() + 1]]) as usize;
            let start = at + head.len() + 2;
            if let Some(data) = buf.get(start..start + n) {
                if let Ok(skin) = ch::decode_relay(data) {
                    out.push(skin);
                    at = start + n;
                    continue;
                }
            }
        }
        at += 1;
    }
    out
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < Duration::from_secs(120), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn skins_cross_real_sockets_to_the_registered_clients_only() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().net_mode = true;
    let mut listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    let port = listener.local_port();
    let round = |server: &mut Server, listener: &mut Listener, clients: &mut [&mut Client]| {
        listener.poll(server);
        server.tick();
        listener.poll(server);
        std::thread::sleep(Duration::from_millis(3));
        for c in clients.iter_mut() {
            c.read_available();
        }
    };
    let mut a = Client::connect(port);
    let mut b = Client::connect(port);
    let mut v = Client::connect(port);
    for (c, name) in [(&mut a, "alice"), (&mut b, "bob"), (&mut v, "vanilla")] {
        log_in(c, port, name, &mut |c| round(&mut server, &mut listener, &mut [c]));
        let t = Instant::now();
        while !server.net().players.iter().any(|p| p.name == name) {
            round(&mut server, &mut listener, &mut [c]);
            assert!(t.elapsed() < Duration::from_secs(60), "{name} did not log in");
        }
    }
    for _ in 0..3 {
        round(&mut server, &mut listener, &mut [&mut a, &mut b, &mut v]);
    }
    a.inbuf.clear();
    b.inbuf.clear();
    v.inbuf.clear();
    // alice announces the channel and shares her skin; bob and the vanilla client are not told (bob has not registered yet)
    send_payload(&mut a, ch::REGISTER, ch::register_payload());
    send_payload(&mut a, ch::CHANNEL, ch::encode_upload(&sheet(10)).unwrap());
    // the vanilla client uploads the channel's payload without registering; its REGISTER names another channel
    send_payload(&mut v, ch::REGISTER, b"MC|Other".to_vec());
    send_payload(&mut v, ch::CHANNEL, ch::encode_upload(&sheet(30)).unwrap());
    for _ in 0..6 {
        round(&mut server, &mut listener, &mut [&mut a, &mut b, &mut v]);
    }
    assert!(skins_in(&b.inbuf).is_empty(), "bob has not registered");
    // bob registers late: alice's skin arrives, exactly as she uploaded it; he shares his own
    send_payload(&mut b, ch::REGISTER, ch::register_payload());
    wait("bob gets alice's skin", || {
        round(&mut server, &mut listener, &mut [&mut a, &mut b, &mut v]);
        !skins_in(&b.inbuf).is_empty()
    });
    assert_eq!(skins_in(&b.inbuf), vec![("alice".to_string(), sheet(10))]);
    send_payload(&mut b, ch::CHANNEL, ch::encode_upload(&sheet(20)).unwrap());
    wait("alice gets bob's skin", || {
        round(&mut server, &mut listener, &mut [&mut a, &mut b, &mut v]);
        !skins_in(&a.inbuf).is_empty()
    });
    assert_eq!(skins_in(&a.inbuf), vec![("bob".to_string(), sheet(20))]);
    for _ in 0..10 {
        round(&mut server, &mut listener, &mut [&mut a, &mut b, &mut v]);
    }
    assert!(skins_in(&v.inbuf).is_empty(), "the vanilla client got no skin");
    assert!(!v.inbuf.is_empty() && !v.closed, "(it is connected and served)");
    assert_eq!(skins_in(&a.inbuf).len(), 1, "and alice got only bob's");
}

/// Starts the real `mc_serve` with the given `server.properties` text and runs the two-client exchange against it; returns what each
/// client received.
type Skins = Vec<(String, Vec<u8>)>;

fn run_binary(properties: &str) -> (Skins, Skins) {
    let tmp = std::env::temp_dir().join(format!("mc_skin_live_{}_{}", std::process::id(), properties.len()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("server.properties"), properties).unwrap();
    let port = free_port();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mc_serve"))
        .args(["--world", tmp.join("world").to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--host", "127.0.0.1", "--port", &port.to_string(), "--seed", "3", "--view", "3"])
        .current_dir(&tmp)
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("mc_serve starts");
    let stderr = child.stderr.take().unwrap();
    let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
            sink.lock().unwrap().push(l);
        }
    });
    let text = || lines.lock().unwrap().join("\n");
    wait("the server starts", || text().contains("Listening on"));
    let mut a = Client::connect(port);
    let mut b = Client::connect(port);
    for (c, name) in [(&mut a, "alice"), (&mut b, "bob")] {
        log_in(c, port, name, &mut |c| {
            c.read_available();
            std::thread::sleep(Duration::from_millis(5));
        });
        wait(name, || {
            c.read_available();
            text().contains(&format!("{name} ["))
        });
    }
    send_payload(&mut a, ch::REGISTER, ch::register_payload());
    send_payload(&mut a, ch::CHANNEL, ch::encode_upload(&sheet(10)).unwrap());
    std::thread::sleep(Duration::from_millis(300));
    send_payload(&mut b, ch::REGISTER, ch::register_payload());
    send_payload(&mut b, ch::CHANNEL, ch::encode_upload(&sheet(20)).unwrap());
    // (the server ticks by itself at 20 Hz: a few seconds are plenty)
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        a.read_available();
        b.read_available();
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = (skins_in(&a.inbuf), skins_in(&b.inbuf));
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&tmp);
    got
}

#[test]
fn the_mc_serve_binary_relays_skins_between_two_clients() {
    let (a, b) = run_binary("level-seed=3\n");
    assert_eq!(b, vec![("alice".to_string(), sheet(10))], "bob received alice's sheet");
    assert_eq!(a, vec![("bob".to_string(), sheet(20))], "alice received bob's sheet");
}

#[test]
fn share_skins_false_in_server_properties_stops_the_relay() {
    let (a, b) = run_binary("share-skins=false\n");
    assert!(a.is_empty() && b.is_empty(), "nothing is relayed: {} / {}", a.len(), b.len());
}

/// Whether the bytes hold `text` as a UTF-16BE string (the kick reason of packet 255).
fn has_text(buf: &[u8], text: &str) -> bool {
    let needle: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    buf.windows(needle.len()).any(|w| w == needle.as_slice())
}

/// A payload with no compat added (the test plays an older client too).
fn send_payload_raw(c: &mut Client, channel: &str, data: Vec<u8>) {
    c.send_packet(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) });
}

#[test]
fn join_compat_check_kicks_other_builds_of_ours_and_leaves_vanilla_alone() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().net_mode = true;
    let mut listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    listener.server_compat = 27;
    let port = listener.local_port();
    let round = |server: &mut Server, listener: &mut Listener, clients: &mut [&mut Client]| {
        listener.poll(server);
        server.tick();
        listener.poll(server);
        std::thread::sleep(Duration::from_millis(3));
        for c in clients.iter_mut() {
            c.read_available();
        }
    };
    let mut clients: Vec<(Client, &str)> = ["old", "lower", "higher", "same", "vanilla"].iter().map(|n| (Client::connect(port), *n)).collect();
    for (c, name) in clients.iter_mut() {
        log_in(c, port, name, &mut |c| round(&mut server, &mut listener, &mut [c]));
        let t = Instant::now();
        while !server.net().players.iter().any(|p| p.name == *name) {
            round(&mut server, &mut listener, &mut [c]);
            assert!(t.elapsed() < Duration::from_secs(60), "{name} did not log in");
        }
        c.inbuf.clear();
    }
    let compat = mc_net::compat_channel::encode;
    // a build from before the check: REGISTER with our channels and no compat
    send_payload_raw(&mut clients[0].0, "REGISTER", ch::register_payload());
    send_payload_raw(&mut clients[1].0, mc_net::compat_channel::CHANNEL, compat(26));
    send_payload_raw(&mut clients[1].0, "REGISTER", ch::register_payload());
    send_payload_raw(&mut clients[2].0, mc_net::compat_channel::CHANNEL, compat(28));
    send_payload_raw(&mut clients[2].0, "REGISTER", ch::register_payload());
    send_payload_raw(&mut clients[3].0, mc_net::compat_channel::CHANNEL, compat(27));
    send_payload_raw(&mut clients[3].0, "REGISTER", ch::register_payload());
    // the vanilla protocol: no REGISTER of ours, no compat
    send_payload_raw(&mut clients[4].0, "REGISTER", b"MC|Other".to_vec());
    for _ in 0..10 {
        listener.poll(&mut server);
        server.tick();
        listener.poll(&mut server);
        std::thread::sleep(Duration::from_millis(3));
        for (c, _) in clients.iter_mut() {
            c.read_available();
        }
    }
    let text = |i: usize| clients[i].0.inbuf.clone();
    assert!(has_text(&text(0), "Outdated client: please update to"), "a build with no compat is kicked");
    assert!(has_text(&text(1), "Outdated client: please update to"), "a lower compat is kicked");
    assert!(has_text(&text(2), "Outdated server"), "a higher compat is kicked");
    assert!(!has_text(&text(3), "Outdated"), "the same compat joins");
    assert!(!has_text(&text(4), "Outdated"), "a vanilla-protocol client is not checked");
    let names: Vec<String> = server.net().players.iter().map(|p| p.name.clone()).collect();
    assert!(names.contains(&"same".to_string()) && names.contains(&"vanilla".to_string()), "{names:?}");
    assert!(!names.contains(&"old".to_string()) && !names.contains(&"higher".to_string()), "{names:?}");
}
