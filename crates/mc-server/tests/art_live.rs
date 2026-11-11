//! CUSTOM-ART A2 live: the `MCRS|Art` channel over real loopback sockets (127.0.0.1), with the encrypted login of a real client and the client's own `ArtClient`
//! (`mc_net::art_client`) on the other end: an upload in chunks, the server's store in the world folder, a download by another client, the client cache, dedup,
//! resume of an upload after a lost connection, the quota, a hash that does not match and garbage bytes.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{ClientReply, CustomPayload, Key};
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

// ---------------------------------------------------------------------------------------------------------------- the art client over a socket

use mc_net::art_channel::{self as ch, Code, Kind, Meta, ToClient, ToServer};
use mc_net::art_client::{ArtCache, ArtClient, ArtEvent, DEFAULT_CACHE_BYTES};
use mc_server::art_net::{ArtConfig, ArtState};
use std::path::PathBuf;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("mc_art_live_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn send_payload(c: &mut Client, channel: &str, data: Vec<u8>) {
    // (a client of our protocol says its compat before its REGISTER: the listener kicks one that does not)
    if channel == "REGISTER" && mc_net::compat_channel::registers_ours(&data) {
        let compat = mc_net::compat_channel::encode(mc_update::COMPAT);
        c.send_packet(&CustomPayload { channel: JString::from(mc_net::compat_channel::CHANNEL), size: compat.len() as i32, data: Some(compat) });
    }
    c.send_packet(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) });
}

/// The `MCRS|Art` payloads in the bytes a client received, removed from the buffer (with the bytes before them). A packet is found by its head - id 250, the
/// channel's UTF-16 string - and its length; an incomplete one stays for the next read.
fn art_payloads(buf: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut head = vec![250u8];
    head.extend((ch::CHANNEL.len() as u16).to_be_bytes());
    head.extend(ch::CHANNEL.encode_utf16().flat_map(|u| u.to_be_bytes()));
    let mut out = Vec::new();
    let mut at = 0;
    let mut incomplete = None;
    while at + head.len() + 2 <= buf.len() {
        if buf[at..].starts_with(&head) {
            let n = u16::from_be_bytes([buf[at + head.len()], buf[at + head.len() + 1]]) as usize;
            let start = at + head.len() + 2;
            match buf.get(start..start + n) {
                Some(data) => {
                    out.push(data.to_vec());
                    at = start + n;
                    continue;
                }
                None => {
                    incomplete = Some(at);
                    break;
                }
            }
        }
        at += 1;
    }
    // (bytes that might be the start of a head are kept)
    let cut = incomplete.unwrap_or(at);
    buf.drain(..cut.min(buf.len()));
    out
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < Duration::from_secs(120), "timed out: {what}");
    }
}

/// A logged-in client with an art client of its own.
struct Peer {
    c: Client,
    art: ArtClient,
    events: Vec<ArtEvent>,
    /// The `UploadChunk` messages this peer sent.
    chunks_sent: usize,
}

impl Peer {
    fn new(c: Client, cache: &std::path::Path) -> Peer {
        Peer { c, art: ArtClient::new(ArtCache::new(cache, DEFAULT_CACHE_BYTES)), events: Vec::new(), chunks_sent: 0 }
    }

    fn register(&mut self) {
        send_payload(&mut self.c, ch::REGISTER, ch::register_payload());
    }

    /// Reads what arrived, feeds the art client and sends what it wants to send.
    fn pump(&mut self) {
        self.c.read_available();
        for p in art_payloads(&mut self.c.inbuf) {
            let _ = self.art.on_message(&p);
        }
        self.events.extend(self.art.take_events());
        for p in self.art.poll() {
            if matches!(ToServer::decode(&p), Ok(ToServer::Chunk { .. })) {
                self.chunks_sent += 1;
            }
            send_payload(&mut self.c, ch::CHANNEL, p);
        }
    }

    fn event(&mut self, f: impl Fn(&ArtEvent) -> bool) -> Option<ArtEvent> {
        let i = self.events.iter().position(f)?;
        Some(self.events.remove(i))
    }
}

struct Rig {
    server: Server,
    listener: Listener,
    port: u16,
}

impl Rig {
    fn new(art: ArtState) -> Rig {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 16);
        server.net().arbitrary_attr_hashes = true;
        server.net().net_mode = true;
        server.net().art = art;
        let listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
        let port = listener.local_port();
        Rig { server, listener, port }
    }

    fn serve(&mut self) {
        self.listener.poll(&mut self.server);
        self.server.tick();
        self.listener.poll(&mut self.server);
        std::thread::sleep(Duration::from_millis(3));
    }

    /// One server tick with the sockets served before and after, then every peer's turn.
    fn round(&mut self, peers: &mut [&mut Peer]) {
        self.serve();
        for p in peers.iter_mut() {
            p.pump();
        }
    }

    /// Logs `name` in and registers the channel; returns once the `Hello` is in.
    fn login(&mut self, name: &str, cache: &std::path::Path) -> Peer {
        let mut c = Client::connect(self.port);
        let port = self.port;
        log_in(&mut c, port, name, &mut |c| {
            self.serve();
            c.read_available();
        });
        let t = Instant::now();
        while !self.server.net().players.iter().any(|p| p.name == name) {
            self.serve();
            c.read_available();
            assert!(t.elapsed() < Duration::from_secs(60), "{name} did not log in");
        }
        c.inbuf.clear();
        let mut peer = Peer::new(c, cache);
        for _ in 0..3 {
            self.round(&mut [&mut peer]);
        }
        peer.c.inbuf.clear();
        peer.register();
        wait("the Hello", || {
            self.round(&mut [&mut peer]);
            peer.event(|e| matches!(e, ArtEvent::Hello(_))).is_some()
        });
        peer
    }
}

/// A canonical PNG for a painting of `w` x `h` blocks at `px` pixels per block, noise so it does not shrink.
fn picture(w: u32, h: u32, px: u32, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_add(1);
    let rgba: Vec<u8> = (0..w * px * h * px * 4)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    mc_server::art_validate::encode_png(w * px, h * px, &rgba)
}

fn upload_until_done(rig: &mut Rig, peer: &mut Peer, other: &mut Peer) -> ArtEvent {
    let mut done = None;
    wait("the upload ends", || {
        rig.round(&mut [peer, other]);
        done = peer.event(|e| matches!(e, ArtEvent::Upload { .. }));
        done.is_some()
    });
    done.unwrap()
}

#[test]
fn art_is_uploaded_by_one_client_downloaded_by_another_and_cached() {
    let (world, ca, cb) = (Tmp::new("rt_world"), Tmp::new("rt_ca"), Tmp::new("rt_cb"));
    let mut rig = Rig::new(ArtState::open(&world.0, ArtConfig::default()).unwrap());
    let mut a = rig.login("alice", &ca.0);
    let mut b = rig.login("bob", &cb.0);
    let h = *a.art.hello().expect("alice got a Hello");
    assert!(h.enabled && h.may_upload && h.max_px == 64);
    // 4x4 blocks at 64 px: 256 x 256 noise, about 262 kB, nine chunks
    let bytes = picture(4, 4, 64, 1);
    assert!(bytes.len() > 4 * ch::CHUNK, "{}", bytes.len());
    let hash = a.art.start_upload(Meta::Painting { w: 4, h: 4, px: 64 }, "Big View", 13, bytes.clone()).unwrap();
    let ev = upload_until_done(&mut rig, &mut a, &mut b);
    assert_eq!(ev, ArtEvent::Upload { hash, code: Code::Ok });
    assert_eq!(a.chunks_sent, bytes.len().div_ceil(ch::CHUNK));
    let blob = mc_server::art_store::blob_path(&world.0, &ch::hex(&hash), Kind::Painting).unwrap();
    assert_eq!(std::fs::read(blob).unwrap(), bytes, "stored by its hash in the world folder");
    // bob downloads it on demand
    b.art.want(hash, Kind::Painting);
    wait("bob has the file", || {
        rig.round(&mut [&mut a, &mut b]);
        b.event(|e| matches!(e, ArtEvent::Ready { .. })).is_some()
    });
    assert_eq!(b.art.cache().get(&hash, Kind::Painting).unwrap(), bytes);
    // the same file offered again is not sent again (dedup): the server already has it
    let again = b.art.start_upload(Meta::Painting { w: 4, h: 4, px: 64 }, "Copy", 13, bytes.clone()).unwrap();
    assert_eq!(again, hash);
    let ev = upload_until_done(&mut rig, &mut b, &mut a);
    assert_eq!(ev, ArtEvent::Upload { hash, code: Code::Ok });
    assert_eq!(b.chunks_sent, 0, "no byte of a stored file is sent");
    assert_eq!(rig.server.net().art.store().unwrap().len(), 1);
    // a client with the file in its cache (a later session, another server) asks for nothing
    let mut fresh = rig.login("carol", &cb.0);
    fresh.art.want(hash, Kind::Painting);
    assert!(fresh.art.poll().is_empty(), "a cache hit sends nothing");
    assert!(fresh.art.take_events().contains(&ArtEvent::Ready { hash, kind: Kind::Painting }));
    // and a file the server does not have is reported missing
    let nothing = ch::sha256(b"nothing here");
    fresh.art.want(nothing, Kind::Disc);
    wait("missing", || {
        rig.round(&mut [&mut a, &mut b, &mut fresh]);
        fresh.event(|e| matches!(e, ArtEvent::Missing(_))).is_some()
    });
}

#[test]
fn an_upload_resumes_after_the_connection_is_lost() {
    let (world, ca) = (Tmp::new("rs_world"), Tmp::new("rs_ca"));
    let mut rig = Rig::new(ArtState::open(&world.0, ArtConfig::default()).unwrap());
    let mut a = rig.login("alice", &ca.0);
    let mut spare = rig.login("spare", &ca.0);
    let bytes = picture(4, 4, 64, 2);
    let total_chunks = bytes.len().div_ceil(ch::CHUNK);
    let hash = a.art.start_upload(Meta::Painting { w: 4, h: 4, px: 64 }, "Big View", 13, bytes.clone()).unwrap();
    // the first connection gets part of the way: the server holds some chunks
    wait("a part is stored", || {
        rig.round(&mut [&mut a, &mut spare]);
        rig.server.net().art.partial_len("alice").is_some_and(|n| n >= ch::CHUNK)
    });
    // ... and the socket is closed (the upload is still in the client's memory, as it is in the game's Easel screen)
    a.c.stream.shutdown(std::net::Shutdown::Both).unwrap();
    let mut art = std::mem::replace(&mut a.art, ArtClient::new(ArtCache::new(&ca.0, DEFAULT_CACHE_BYTES)));
    drop(a);
    for _ in 0..30 {
        rig.round(&mut [&mut spare]);
    }
    assert!(!rig.server.net().players.iter().any(|p| p.name == "alice"), "alice left");
    let held = rig.server.net().art.partial_len("alice").expect("the server kept the partial upload");
    assert!(held >= ch::CHUNK && held < bytes.len(), "{held}");
    // she reconnects with the same art client on a new connection
    art.reset_connection();
    let mut c = Client::connect(rig.port);
    let port = rig.port;
    log_in(&mut c, port, "alice", &mut |c| {
        rig.serve();
        c.read_available();
    });
    let mut a2 = Peer::new(c, &ca.0);
    a2.art = art;
    wait("alice is back", || {
        rig.round(&mut [&mut a2, &mut spare]);
        rig.server.net().players.iter().any(|p| p.name == "alice")
    });
    a2.c.inbuf.clear();
    a2.register();
    wait("the upload finishes after the reconnect", || {
        rig.round(&mut [&mut a2, &mut spare]);
        a2.event(|e| matches!(e, ArtEvent::Upload { code: Code::Ok, .. })).is_some()
    });
    assert_eq!(a2.chunks_sent, total_chunks - held / ch::CHUNK, "it continued at the {held} bytes the server held");
    let blob = mc_server::art_store::blob_path(&world.0, &ch::hex(&hash), Kind::Painting).unwrap();
    assert_eq!(std::fs::read(blob).unwrap(), bytes);
}

#[test]
fn the_quota_a_bad_hash_and_garbage_are_refused_over_the_wire_and_the_connection_survives() {
    let (world, ca) = (Tmp::new("q_world"), Tmp::new("q_ca"));
    let small = picture(1, 1, 16, 1);
    let cfg = ArtConfig { painting_quota_bytes: small.len() as u64 + 10, disc_quota_bytes: 0, ..ArtConfig::default() };
    let mut rig = Rig::new(ArtState::open(&world.0, cfg).unwrap());
    let mut a = rig.login("alice", &ca.0);
    let mut other = rig.login("bob", &ca.0);
    // the quota: the first fits, the second does not
    let meta = Meta::Painting { w: 1, h: 1, px: 16 };
    a.art.start_upload(meta, "one", 13, small.clone()).unwrap();
    assert!(matches!(upload_until_done(&mut rig, &mut a, &mut other), ArtEvent::Upload { code: Code::Ok, .. }));
    let second = picture(1, 1, 16, 2);
    let h2 = a.art.start_upload(meta, "two", 13, second).unwrap();
    assert_eq!(upload_until_done(&mut rig, &mut a, &mut other), ArtEvent::Upload { hash: h2, code: Code::Quota });
    // the server sent the used space in the Hello after the first upload
    assert!(a.art.hello().is_some_and(|h| h.used_bytes == small.len() as u64 && h.quota_bytes == small.len() as u64 + 10));
    // a hash that does not match the bytes: raw messages, as a modified client could send them
    let real = picture(1, 1, 16, 3);
    let lie = ch::sha256(b"not these bytes");
    let begin = ToServer::Begin(ch::Begin { hash: lie, total: real.len() as u32, window: 13, meta, title: "lie".into() });
    send_payload(&mut other.c, ch::CHANNEL, begin.encode().unwrap());
    send_payload(&mut other.c, ch::CHANNEL, ToServer::Chunk { hash: lie, offset: 0, data: real.clone() }.encode().unwrap());
    // a declaration over the limit, and bytes that are not a message at all
    let huge = ToServer::Begin(ch::Begin { hash: ch::sha256(b"huge"), total: 100 << 20, window: 13, meta, title: String::new() });
    send_payload(&mut other.c, ch::CHANNEL, huge.encode().unwrap());
    send_payload(&mut other.c, ch::CHANNEL, vec![0xff; 30_000]);
    send_payload(&mut other.c, ch::CHANNEL, vec![ch::VERSION, 17, 1, 2, 3]);
    let mut results = Vec::new();
    wait("the refusals arrive", || {
        rig.serve();
        a.pump();
        other.c.read_available();
        for p in art_payloads(&mut other.c.inbuf) {
            if let Ok(ToClient::Result { code, .. }) = ToClient::decode(&p) {
                results.push(code);
            }
        }
        results.len() >= 3
    });
    assert_eq!(&results[..3], &[Code::Continue, Code::Mismatch, Code::TooBig]);
    // nothing of it was stored, and the connection is alive: bob can still upload a real file
    assert_eq!(rig.server.net().art.store().unwrap().len(), 1);
    assert!(!other.c.closed);
    other.art.start_upload(meta, "real", 13, real).unwrap();
    assert!(matches!(upload_until_done(&mut rig, &mut other, &mut a), ArtEvent::Upload { code: Code::Ok, .. }));
    assert_eq!(rig.server.net().art.store().unwrap().len(), 2);
}

#[test]
fn a_removal_is_pushed_to_clients_that_cached_the_file_a_restore_brings_it_back_and_a_late_joiner_is_told() {
    let (world, ca, cb, cc) = (Tmp::new("rv_world"), Tmp::new("rv_ca"), Tmp::new("rv_cb"), Tmp::new("rv_cc"));
    let mut rig = Rig::new(ArtState::open(&world.0, ArtConfig::default()).unwrap());
    let mut a = rig.login("alice", &ca.0);
    let mut b = rig.login("bob", &cb.0);
    let bytes = picture(2, 2, 16, 7);
    let hash = a.art.start_upload(Meta::Painting { w: 2, h: 2, px: 16 }, "Pic", 13, bytes.clone()).unwrap();
    assert_eq!(upload_until_done(&mut rig, &mut a, &mut b), ArtEvent::Upload { hash, code: Code::Ok });
    b.art.want(hash, Kind::Painting);
    wait("bob has the file", || {
        rig.round(&mut [&mut a, &mut b]);
        b.event(|e| matches!(e, ArtEvent::Ready { .. })).is_some()
    });
    assert!(a.art.cache().has(&hash, Kind::Painting) && b.art.cache().has(&hash, Kind::Painting), "both cached it");
    // the operator removes it: both clients delete their copy and are told to show the fallback
    mc_server::console::run(&mut rig.server, &format!("art delete {}", ch::hex(&hash)), 0);
    let (mut a_told, mut b_told) = (false, false);
    wait("the removal reaches both", || {
        rig.round(&mut [&mut a, &mut b]);
        a_told |= a.event(|e| matches!(e, ArtEvent::Revoked { .. })).is_some();
        b_told |= b.event(|e| matches!(e, ArtEvent::Revoked { .. })).is_some();
        a_told && b_told
    });
    assert!(!a.art.cache().has(&hash, Kind::Painting) && !b.art.cache().has(&hash, Kind::Painting), "the cached copies are deleted");
    b.art.want(hash, Kind::Painting);
    assert!(b.art.poll().is_empty(), "a removed file is not asked for");
    assert_eq!(b.art.take_events(), vec![ArtEvent::Removed(hash)]);
    // the operator restores it: both clients hear it, and a want downloads it again
    mc_server::console::run(&mut rig.server, &format!("art restore {}", ch::hex(&hash)), 0);
    let (mut a_back, mut b_back) = (false, false);
    wait("the restore reaches both", || {
        rig.round(&mut [&mut a, &mut b]);
        a_back |= a.event(|e| matches!(e, ArtEvent::Restored(_))).is_some();
        b_back |= b.event(|e| matches!(e, ArtEvent::Restored(_))).is_some();
        a_back && b_back
    });
    b.art.want(hash, Kind::Painting);
    wait("bob downloads it again", || {
        rig.round(&mut [&mut a, &mut b]);
        b.event(|e| matches!(e, ArtEvent::Ready { .. })).is_some()
    });
    assert_eq!(b.art.cache().get(&hash, Kind::Painting).unwrap(), bytes);
    // removed again; carol joins afterwards with the file in her cache (from another server): the Hello is followed by the removal
    mc_server::console::run(&mut rig.server, &format!("art delete {}", ch::hex(&hash)), 0);
    ArtCache::new(&cc.0, DEFAULT_CACHE_BYTES).put(&hash, Kind::Painting, &bytes).unwrap();
    let mut c = rig.login("carol", &cc.0);
    wait("carol is told at the join", || {
        rig.round(&mut [&mut a, &mut b, &mut c]);
        c.event(|e| matches!(e, ArtEvent::Revoked { hash: h, .. } if *h == hash)).is_some()
    });
    assert!(!c.art.cache().has(&hash, Kind::Painting), "her cached copy is deleted at the join");
}
