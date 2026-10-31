//! The socket layer forwards the client's packets 27 (player input), 107 (creative menu slot) and 202 (player abilities) to
//! the player's handler (D199: `netio.rs`'s list of the ids a logged-in connection passes on; it is now the handler's own
//! `HANDLED_IDS`). A real client connection logs in through the handshake, the RSA key exchange and AES/CFB8, then sends the
//! bytes of the packets; the handler's effect is what is checked.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_net::packets::{ClientReply, Key, PlayerAbilities};
use mc_net::packets_gen::{ClientStatus, Handshake};
use mc_net::{In, JString, Out, Packet};
use mc_server::handler::HANDLED_IDS;
use mc_server::netio::{is_queued, Listener};
use mc_server::Server;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use std::io::{Read, Write};
use std::net::TcpStream;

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
    /// Bytes received (decrypted) and not yet parsed.
    inbuf: Vec<u8>,
}

impl Client {
    /// Reads what arrived and answers its keep-alives at once (as the client's frame loop does); the other packets are left in place.
    /// Returns how many were answered.
    fn answer_keepalives(&mut self) -> usize {
        self.read_available();
        let ids = mc_net::take_keepalives(&mut self.inbuf);
        for id in &ids {
            self.send(0, &id.to_be_bytes());
        }
        ids.len()
    }

    fn send(&mut self, id: u8, body: &[u8]) {
        let mut bytes = vec![id];
        bytes.extend_from_slice(body);
        if let Some(e) = &mut self.enc {
            e.encrypt(&mut bytes);
        }
        self.stream.write_all(&bytes).expect("the server is listening");
    }

    fn send_packet(&mut self, p: &dyn Packet) {
        let mut o = Out::new();
        p.write(&mut o).expect("the packet encodes");
        let id = p.id();
        let body = o.buf.clone();
        self.send(id, &body);
    }

    fn read_available(&mut self) {
        let mut buf = [0u8; 65536];
        loop {
            match self.stream.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => {
                    let mut chunk = buf[..n].to_vec();
                    if let Some(d) = &mut self.dec {
                        d.decrypt(&mut chunk);
                    }
                    self.inbuf.extend_from_slice(&chunk);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(e) => panic!("the connection broke: {e}"),
            }
        }
    }
}

/// One round of the server loop (`mc_serve`): the sockets, the tick, the sockets again; then the client reads.
fn pump(server: &mut Server, listener: &mut Listener, client: &mut Client, rounds: usize) {
    for _ in 0..rounds {
        listener.poll(server);
        server.tick();
        listener.poll(server);
        std::thread::sleep(std::time::Duration::from_millis(3));
        client.read_available();
        if client.dec.is_some() {
            // (what the server sends after the login is not looked at)
            client.inbuf.clear();
        }
    }
}

fn packet_107(slot: i16, id: i16, size: u8, damage: i16) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(slot.to_be_bytes());
    b.extend(id.to_be_bytes());
    b.push(size);
    b.extend(damage.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b
}

fn packet_27(sideways: f32, forward: f32, jumping: bool, sneaking: bool) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(sideways.to_be_bytes());
    b.extend(forward.to_be_bytes());
    b.push(jumping as u8);
    b.push(sneaking as u8);
    b
}

/// A server with the listener, and a client that has logged in as "sock".
fn login() -> (Server, Listener, Client, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let mut listener = Listener::bind("127.0.0.1", 0, "test").expect("a loopback port");
    let port = listener.local_port();
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
    stream.set_nonblocking(true).unwrap();
    stream.set_nodelay(true).unwrap();
    let mut client = Client { stream, enc: None, dec: None, inbuf: Vec::new() };
    // the handshake: the server answers with its key and a nonce
    let hs = Handshake { version: 78, username: JString::from("sock"), address: JString::from("localhost"), port: port.into() };
    client.send_packet(&hs);
    let key = loop {
        pump(&mut server, &mut listener, &mut client, 1);
        if client.inbuf.first() == Some(&253) {
            let mut k = Key::default();
            let mut r = In::new(&client.inbuf[1..]);
            if k.read(&mut r).is_ok() {
                break k;
            }
        }
    };
    client.inbuf.clear();
    // the key exchange: the secret and the nonce under the server's public key; the server's empty answer is in the clear
    let public = RsaPublicKey::from_public_key_der(key.publicKey.as_ref().expect("a public key")).expect("a key");
    let secret = [7u8, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let mut rng = rand::thread_rng();
    let reply = ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, &key.nonce).unwrap() };
    client.send_packet(&reply);
    loop {
        pump(&mut server, &mut listener, &mut client, 1);
        if client.inbuf.first() == Some(&252) && client.inbuf.len() >= 5 {
            break;
        }
    }
    client.inbuf.clear();
    client.enc = Some(Cfb8::new(&secret));
    client.dec = Some(Cfb8::new(&secret));
    // ClientStatus 0: the login
    client.send_packet(&ClientStatus { status: 0 });
    let idx = loop {
        pump(&mut server, &mut listener, &mut client, 1);
        if let Some(i) = server.net().players.iter().position(|p| p.name == "sock") {
            break i;
        }
    };
    pump(&mut server, &mut listener, &mut client, 3);
    (server, listener, client, idx)
}

#[test]
fn creative_slot_and_player_input_packets_reach_the_handler() {
    let (mut server, mut listener, mut client, idx) = login();
    let eid = server.net().players[idx].eid;
    // packet 107: a creative player's set of a hotbar slot
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 1);
    client.send(107, &packet_107(36, 1, 12, 0));
    pump(&mut server, &mut listener, &mut client, 3);
    match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => {
            let s = mc_core::menu::slot_of(&p.inventory, &p.menu, 36).map(|s| (s.id, s.size));
            assert_eq!(s, Some((1, 12)), "the creative slot packet reached the handler");
        }
        _ => panic!("the player"),
    }
    // packet 27: a rider's input
    let (x, y, z) = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.shape.min_y, p.base.z),
        _ => panic!("the player"),
    };
    let cart = server.world.new_minecart(0, x, y, z);
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(cart, t));
    let vid = *server.world.entity_map.iter().find(|(_, e)| matches!(e, Entity::Minecart(_))).map(|(k, _)| k).expect("the cart");
    server.with_net(|_net, world| {
        mc_server::handler::with_player(world, eid, |w, p| w.player_start_riding(p, Some(vid)));
    });
    client.send(27, &packet_27(0.5, 1.0, false, false));
    pump(&mut server, &mut listener, &mut client, 1);
    match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => {
            assert_eq!((p.living.sideways_speed, p.living.forward_speed), (0.5, 1.0), "the input packet reached the handler");
        }
        _ => panic!("the player"),
    }
}

/// The ids `Net::handle_incoming`'s dispatch arms handle, read from the source: the arms are the lines indented exactly 12
/// spaces (`            10 => {`, `            101 => return ...`), up to the catch-all `other => panic!`.
fn dispatch_arm_ids() -> Vec<u8> {
    let src = include_str!("../src/handler.rs");
    let body = &src[src.find("pub(crate) fn handle_incoming").expect("the dispatch")..];
    let body = &body[..body.find("other => panic!").expect("the catch-all arm")];
    let mut ids = Vec::new();
    for line in body.lines() {
        let Some(rest) = line.strip_prefix("            ") else { continue };
        if rest.starts_with(' ') {
            continue;
        }
        let Some((pats, _)) = rest.split_once("=>") else { continue };
        for p in pats.split('|') {
            if let Ok(id) = p.trim().parse::<u8>() {
                ids.push(id);
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

#[test]
fn every_dispatch_arm_is_passed_to_the_tick() {
    // HANDLED_IDS is the list the socket layer uses: it must be the dispatch's arms, no more, no fewer
    let mut listed = HANDLED_IDS.to_vec();
    listed.sort_unstable();
    assert_eq!(dispatch_arm_ids(), listed, "HANDLED_IDS (handler.rs) and the handle_incoming arms disagree");
    for &id in HANDLED_IDS {
        assert!(is_queued(id), "{id} is handled but not queued");
    }
    assert!(is_queued(202), "PlayerAbilities (flying) must reach the handler");
    // the connection closing (255) is the socket layer's own case, and no other id is queued
    assert!(!is_queued(255));
    for id in 0..=254u8 {
        assert_eq!(is_queued(id), HANDLED_IDS.contains(&id), "{id}");
    }
}

#[test]
fn player_abilities_flying_reaches_the_handler() {
    let (mut server, mut listener, mut client, idx) = login();
    let eid = server.net().players[idx].eid;
    let flying = |server: &Server| match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.abilities.flying,
        _ => panic!("the player"),
    };
    let abilities = |flying: bool| PlayerAbilities { invulnerable: false, flying, allowFlying: true, creativeMode: true, flySpeed: 0.05, walkSpeed: 0.1 };
    // a survival player may not fly: handlePlayerAbilities sets flying = packet.flying && canFly
    client.send_packet(&abilities(true));
    pump(&mut server, &mut listener, &mut client, 3);
    assert!(!flying(&server), "a survival player cannot fly");
    // a creative player's flying is kept
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 1);
    pump(&mut server, &mut listener, &mut client, 1);
    client.send_packet(&abilities(true));
    pump(&mut server, &mut listener, &mut client, 3);
    assert!(flying(&server), "the creative player's flying reached the handler");
    client.send_packet(&abilities(false));
    pump(&mut server, &mut listener, &mut client, 3);
    assert!(!flying(&server), "the player stopped flying");
}

/// TAB-PING: the keep-alive round trip on loopback is the wire's, not a tick's. The server ticks every 50 ms and waits between the ticks
/// as `mc_serve` does; the client answers as soon as it reads. The old stamp (at the tick that handled the answer) put 25-50 ms on it.
#[test]
fn the_keepalive_ping_on_loopback_is_the_round_trip_not_a_tick() {
    let (mut server, mut listener, mut client, idx) = login();
    // (the ping is measured in network mode only: a real socket server)
    server.net().net_mode = true;
    let mut replies = 0usize;
    let mut next = std::time::Instant::now();
    for tick_n in 0..100 {
        // (the first 40 ticks are the login burst: the chunks sent after the login are read before the first answer, so the steady
        // state is measured from tick 40 on, with the ping taken from zero)
        if tick_n == 40 {
            server.net().players[idx].ping = 0;
            replies = 0;
        }
        server.tick();
        next += std::time::Duration::from_millis(50);
        listener.poll_until(&mut server, next, || replies += client.answer_keepalives());
    }
    assert!(replies >= 2, "the keep-alives were answered: {replies}");
    let ping = server.net().players[idx].ping;
    // (under 15 ms: the old tick stamp read 25-50 ms; a loaded test VM adds a few ms of scheduling)
    assert!(ping < 15, "a loopback ping is under 15 ms: {ping} ms");
}
