//! ATM-6 live: the content re-offer over real loopback sockets (127.0.0.1), with the encrypted login of a real client and the client's own
//! `wire::ClientSession` on the other end (what `net_client` does with `MCRS|Content`). A client in the game is offered a changed set of packs
//! again (World Studio's publish), downloads it and swaps its atmosphere without a rejoin; the same set again sends nothing; a client that never
//! answers is not kicked and keeps what it has; the last pack removed sends an empty offer; a client that did not register gets not a byte.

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


// ---------------------------------------------------------------------------------------------------------------- the content client over a socket

use mc_content::atmos::{self, presets, AtmosSet};
use mc_content::wire::{self, ClientSession, Message, ServerOffer};
use mc_content::{ContentPack, Meta as PackMeta};
use std::path::PathBuf;

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("mc_atm6_live_{}_{tag}", std::process::id()));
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
    c.send_packet(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) });
}

/// The `MCRS|Content` payloads in the bytes a client received, removed from the buffer (see `art_live.rs`).
fn content_payloads(buf: &mut Vec<u8>) -> Vec<Vec<u8>> {
    let mut head = vec![250u8];
    head.extend((wire::CHANNEL.len() as u16).to_be_bytes());
    head.extend(wire::CHANNEL.encode_utf16().flat_map(|u| u.to_be_bytes()));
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
    let cut = incomplete.unwrap_or(at);
    buf.drain(..cut.min(buf.len()));
    out
}

/// A pack with one atmosphere profile (the spore forest preset) on `biomes`, as World Studio exports it.
fn pack_bytes(biomes: &[&str], extra_entity: bool) -> Vec<u8> {
    let p = presets::get("spore_forest").expect("a preset");
    let mut profile = p.profile.clone();
    profile.biomes = biomes.iter().map(|s| s.to_string()).collect();
    let list: Vec<(&str, &_)> = p.emitters.iter().map(|(n, e)| (n.as_str(), e)).collect();
    let mut extra = atmos::pack_entries(&p.id, &profile, &list, &[]).expect("its entries");
    if extra_entity {
        extra.insert("entities/x.json".into(), b"{}".to_vec());
    }
    let meta = PackMeta { id: "atmlive".into(), name: "Atmosphere live".into(), author: "ATM-6".into(), version: "1".into(), ..PackMeta::default() };
    ContentPack::build(&meta, "content_live 1", None, extra).expect("the pack builds").to_bytes().expect("bytes")
}

/// What `Host::offer_content` makes of a world holding `pack` (None: no pack).
fn offer_of(tag: &str, pack: Option<Vec<u8>>) -> Option<ServerOffer> {
    let dir = Tmp::new(tag);
    let pack = pack?;
    mc_content::world::add_pack(&dir.0, &pack).expect("the pack is added");
    let c = mc_content::world::open(&dir.0).expect("opens").expect("a pack");
    ServerOffer::from_content(&c).expect("an offer")
}

/// A logged-in client with the content session of `net_client`.
struct Peer {
    c: Client,
    cache: PathBuf,
    session: Option<ClientSession>,
    packs: Vec<(String, ContentPack)>,
    /// Offers received (an empty one counts).
    offers: usize,
    /// Whether it answers the server (an "old client" does not).
    answers: bool,
}

impl Peer {
    fn pump(&mut self) {
        self.c.read_available();
        for p in content_payloads(&mut self.c.inbuf) {
            if !self.answers {
                self.offers += usize::from(matches!(wire::decode(&p), Ok(Message::Offer(_))));
                continue;
            }
            let mut replies = Vec::new();
            match wire::decode(&p) {
                Ok(Message::Offer(items)) if items.is_empty() => {
                    self.offers += 1;
                    self.session = None;
                    self.packs.clear();
                }
                Ok(Message::Offer(items)) => {
                    self.offers += 1;
                    let mut s = ClientSession::new(self.cache.clone());
                    replies = s.on_offer(items).expect("a good offer");
                    if s.is_complete() {
                        self.packs = s.packs();
                    }
                    self.session = Some(s);
                }
                Ok(Message::Chunk { index, offset, data }) => {
                    if let Some(mut s) = self.session.take() {
                        if let Some(ready) = s.on_chunk(index, offset, &data).expect("a good chunk") {
                            self.packs = s.packs();
                            replies.push(ready);
                        }
                        self.session = Some(s);
                    }
                }
                _ => {}
            }
            for r in replies {
                send_payload(&mut self.c, wire::CHANNEL, r);
            }
        }
    }

    /// The profile biomes of the atmosphere this client holds now.
    fn atmosphere_biomes(&self) -> Vec<Vec<String>> {
        AtmosSet::from_packs(self.packs.iter().map(|p| &p.1)).profiles.iter().map(|p| p.def.biomes.clone()).collect()
    }
}

struct Rig {
    server: Server,
    listener: Listener,
    port: u16,
}

impl Rig {
    fn new() -> Rig {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 16);
        server.net().arbitrary_attr_hashes = true;
        server.net().net_mode = true;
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

    fn round(&mut self, peers: &mut [&mut Peer]) {
        self.serve();
        for p in peers.iter_mut() {
            p.pump();
        }
    }

    fn rounds(&mut self, n: usize, peers: &mut [&mut Peer]) {
        for _ in 0..n {
            self.round(peers);
        }
    }

    fn wait(&mut self, what: &str, peers: &mut [&mut Peer], mut done: impl FnMut(&[&mut Peer]) -> bool) {
        let t = Instant::now();
        loop {
            self.round(peers);
            if done(peers) {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "timed out: {what}");
        }
    }

    /// Logs `name` in; `register` lists `MCRS|Content` in its REGISTER.
    fn login(&mut self, name: &str, tmp: &Tmp, register: bool, answers: bool) -> Peer {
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
        let mut peer = Peer { c, cache: tmp.0.join(format!("cache-{name}")), session: None, packs: Vec::new(), offers: 0, answers };
        for _ in 0..3 {
            self.round(&mut [&mut peer]);
        }
        peer.c.inbuf.clear();
        if register {
            send_payload(&mut peer.c, wire::REGISTER, wire::register_payload());
        }
        peer
    }
}

#[test]
fn a_re_offer_replaces_the_profiles_without_a_rejoin_and_an_unchanged_pack_is_a_no_op() {
    let tmp = Tmp::new("flow");
    let mut rig = Rig::new();
    // the world holds the first atmosphere before anyone joins
    assert_eq!(rig.server.net().set_content_offer(offer_of("a", Some(pack_bytes(&["desert"], false)))), 0);
    let mut alice = rig.login("Alice", &tmp, true, true);
    let mut bob = rig.login("Bob", &tmp, true, false);
    let mut carol = rig.login("Carol", &tmp, false, true);
    rig.wait("Alice holds the first atmosphere", &mut [&mut alice, &mut bob, &mut carol], |p| !p[0].packs.is_empty());
    assert_eq!(alice.atmosphere_biomes(), vec![vec!["desert".to_string()]]);
    assert_eq!(alice.offers, 1);
    rig.rounds(10, &mut [&mut alice, &mut bob, &mut carol]);
    assert_eq!(bob.offers, 1, "Bob (an older client) got the offer and did not answer");

    // the Studio publishes a changed pack: the server re-offers it (the count: the two clients that listed the channel)
    let second = pack_bytes(&["forest", "plains"], false);
    let reoffered = rig.server.net().set_content_offer(offer_of("b", Some(second.clone())));
    assert_eq!(reoffered, 2);
    rig.wait("Alice swaps to the second atmosphere", &mut [&mut alice, &mut bob, &mut carol], |p| p[0].atmosphere_biomes() == vec![vec!["forest".to_string(), "plains".to_string()]]);
    assert_eq!(alice.offers, 2);
    assert_eq!(rig.server.net().players.len(), 3, "nobody rejoined, nobody was kicked");
    rig.rounds(10, &mut [&mut alice, &mut bob, &mut carol]);
    bob.c.read_available();
    assert!(!bob.c.closed && !alice.c.closed, "an older client that does not answer is not kicked");
    assert!(bob.packs.is_empty() && bob.offers == 2, "and it keeps what it has");

    // the same pack again (a re-publish of the unchanged content, and one that only adds an entity file): the same hash is no offer at all for the
    // first; the entity change is a new pack for the wire (new hash), whose atmosphere the client sees unchanged
    let same = rig.server.net().set_content_offer(offer_of("b2", Some(second)));
    assert_eq!(same, 0, "the same hash: no client is re-offered");
    rig.rounds(30, &mut [&mut alice, &mut bob, &mut carol]);
    assert_eq!(alice.offers, 2, "not one byte for an unchanged pack");
    let entity = rig.server.net().set_content_offer(offer_of("b3", Some(pack_bytes(&["forest", "plains"], true))));
    assert_eq!(entity, 2);
    rig.wait("Alice gets the entity pack", &mut [&mut alice, &mut bob, &mut carol], |p| p[0].offers == 3);
    rig.rounds(10, &mut [&mut alice, &mut bob, &mut carol]);
    assert_eq!(alice.atmosphere_biomes(), vec![vec!["forest".to_string(), "plains".to_string()]]);
    assert_eq!(mc_content::atmos::atmos_key(alice.packs.iter().map(|p| &p.1)), mc_content::atmos::atmos_key([&ContentPack::build(&PackMeta { id: "atmlive".into(), name: "Atmosphere live".into(), author: "ATM-6".into(), version: "1".into(), ..PackMeta::default() }, "x", None, {
        let p = presets::get("spore_forest").unwrap();
        let mut profile = p.profile.clone();
        profile.biomes = vec!["forest".into(), "plains".into()];
        let list: Vec<(&str, &_)> = p.emitters.iter().map(|(n, e)| (n.as_str(), e)).collect();
        atmos::pack_entries(&p.id, &profile, &list, &[]).unwrap()
    }).unwrap()]), "the entity file did not change the atmosphere key");

    // the last pack removed from the running world: an empty offer, once
    assert_eq!(rig.server.net().set_content_offer(offer_of("none", None)), 0);
    rig.wait("Alice drops the packs", &mut [&mut alice, &mut bob, &mut carol], |p| p[0].offers == 4);
    rig.rounds(20, &mut [&mut alice, &mut bob, &mut carol]);
    assert!(alice.packs.is_empty() && alice.atmosphere_biomes().is_empty());
    assert_eq!(alice.offers, 4, "one empty offer, not one per tick");
    assert!(!alice.c.closed && !bob.c.closed);

    // Carol never listed the channel: not one content byte, whatever happened
    carol.c.read_available();
    assert!(content_payloads(&mut carol.c.inbuf).is_empty() && carol.offers == 0);
}
