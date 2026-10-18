//! K1: the `MCRS|Skin` extension through the real packet path (queued packet 250 -> `handle_incoming` -> the relay in the other players'
//! logs). Only the clients that sent `REGISTER` are sent a skin; a player who did not (a vanilla client) is sent nothing; a client that
//! registers late is sent the skins already shared; `share-skins` off shares nothing.

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::CustomPayload;
use mc_net::skin_channel as ch;
use mc_net::{JString, Out, Packet};
use mc_server::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

fn payload(channel: &str, data: Vec<u8>) -> Vec<u8> {
    let p = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    let mut bytes = vec![250u8];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn sheet(first: u8) -> Vec<u8> {
    let mut s = vec![3u8; ch::SHEET_BYTES];
    s[0] = first;
    s
}

fn send(server: &mut Server, player: usize, channel: &str, data: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(player, t, payload(channel, data));
    server.tick();
}

/// The `MCRS|Skin` packets (250) logged for a player: (name, first byte of the sheet).
fn skins_sent(server: &mut Server, player: usize) -> Vec<(String, u8)> {
    let mut out = Vec::new();
    for s in &server.net().players[player].sent {
        if s.id != 250 {
            continue;
        }
        let mut p = CustomPayload::default();
        let bytes = s.bytes.clone().expect("kept");
        p.read(&mut mc_net::In::new(&bytes)).unwrap();
        if p.channel.to_string_lossy() == ch::CHANNEL {
            let (name, rgba) = ch::decode_relay(p.data.as_deref().unwrap()).expect("a well-formed relay");
            out.push((name, rgba[0]));
        }
    }
    out
}

#[test]
fn skins_go_to_the_registered_clients_only_and_a_late_joiner_gets_the_earlier_ones() {
    let mut server = server();
    let alice = server.login("alice");
    let bob = server.login("bob");
    let vanilla = server.login("vanilla");
    for _ in 0..3 {
        server.tick();
    }
    send(&mut server, alice, ch::REGISTER, ch::register_payload());
    send(&mut server, alice, ch::CHANNEL, ch::encode_upload(&sheet(10)).unwrap());
    // bob registers late: alice's skin comes at once
    send(&mut server, bob, ch::REGISTER, b"MC|Foo\0MCRS|Skin".to_vec());
    assert_eq!(skins_sent(&mut server, bob), vec![("alice".to_string(), 10)]);
    send(&mut server, bob, ch::CHANNEL, ch::encode_upload(&sheet(20)).unwrap());
    assert_eq!(skins_sent(&mut server, alice), vec![("bob".to_string(), 20)]);
    // the vanilla client uploads without registering, and receives nothing
    send(&mut server, vanilla, ch::CHANNEL, ch::encode_upload(&sheet(30)).unwrap());
    for _ in 0..5 {
        server.tick();
    }
    assert!(skins_sent(&mut server, vanilla).is_empty());
    assert_eq!(skins_sent(&mut server, alice).len() + skins_sent(&mut server, bob).len(), 2, "and nobody got the vanilla client's");
    // junk on the channel is ignored by the registered ones, and an unknown channel is ignored as `handleCustomPayload` ignores it
    send(&mut server, alice, ch::CHANNEL, vec![1, 2, 3]);
    send(&mut server, alice, "MCRS|Other", vec![9; 40]);
    assert_eq!(skins_sent(&mut server, bob).len(), 1, "alice's skin at registration, nothing for the junk");
    assert_eq!(server.net().players.len(), 3, "the server went on");
}

#[test]
fn share_skins_off_relays_nothing() {
    let mut server = server();
    server.net().share_skins = false;
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    send(&mut server, alice, ch::REGISTER, ch::register_payload());
    send(&mut server, bob, ch::REGISTER, ch::register_payload());
    send(&mut server, alice, ch::CHANNEL, ch::encode_upload(&sheet(1)).unwrap());
    for _ in 0..3 {
        server.tick();
    }
    assert!(skins_sent(&mut server, bob).is_empty() && skins_sent(&mut server, alice).is_empty());
}
