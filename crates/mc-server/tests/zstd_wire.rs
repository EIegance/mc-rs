//! ZSTD-WIRE: the chunk packets of a player that registered `MCRS|Zstd` carry zstd frames, those of a player that did not (a vanilla client, an
//! older Rust client) carry the zlib streams they always did; both decode to the same chunk bytes; `MC_CHUNK_CODEC=zlib` (`zstd_wire_on`) sends
//! zlib to everyone; the REGISTER message is what marks a player.

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::packets::{CustomPayload, WorldChunks};
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;

const VIEW: i32 = 3;

/// One bulk packet: (is a zstd frame, compressed length, the decoded chunk bytes).
type Bulk = (bool, usize, Vec<Option<Vec<u8>>>);

fn payload(channel: &str, data: Vec<u8>) -> Vec<u8> {
    let p = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn server(zstd_wire_on: bool) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, VIEW, 20, 0);
    let net = server.net();
    net.arbitrary_attr_hashes = true;
    net.keep_bytes_up_to = usize::MAX;
    net.zstd_wire_on = zstd_wire_on;
    server
}

/// The bulk chunk packets (56) a player was sent: (is a zstd frame, compressed length, the chunk bytes of the packet decoded).
fn bulks(s: &mut Server, idx: usize) -> Vec<Bulk> {
    s.net().players[idx]
        .sent
        .iter()
        .filter(|p| p.id == 56)
        .map(|p| {
            let body = p.bytes.as_deref().expect("the bytes are kept");
            let mut w = WorldChunks::default();
            w.read(&mut In::new(body)).expect("the packet decodes, zstd or zlib");
            // [n i16][size i32][light bool][compressed data]
            let comp = &body[7..];
            (mc_core::compression::is_zstd(comp), w.size as usize, w.data.expect("decoded"))
        })
        .collect()
}

fn run(zstd_on: bool, a_registers: bool) -> (Vec<Bulk>, Vec<Bulk>) {
    let mut s = server(zstd_on);
    let a = s.login("a");
    let b = s.login("b");
    s.net().players[a].zstd_wire = a_registers;
    for _ in 0..24 {
        s.tick();
    }
    (bulks(&mut s, a), bulks(&mut s, b))
}

#[test]
fn a_registered_player_gets_zstd_and_the_other_gets_zlib_with_the_same_chunk_bytes() {
    let (a, b) = run(true, true);
    assert!(a.len() >= 3 && a.len() == b.len(), "the view arrives in several bulk packets ({} / {})", a.len(), b.len());
    assert!(a.iter().all(|p| p.0), "every packet of the player that registered is a zstd frame");
    assert!(b.iter().all(|p| !p.0), "the player that did not is sent zlib");
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x.2, y.2, "packet {i}: the same chunk bytes whichever codec carried them");
    }
    let (za, zb): (usize, usize) = (a.iter().map(|p| p.1).sum(), b.iter().map(|p| p.1).sum());
    eprintln!("[zstd-wire] bytes of the view: zstd {za}, zlib {zb}");
    assert!(za > 0 && zb > 0);
    assert!(za * 100 <= zb * 125, "zstd level 1 stays near zlib 6 on size ({za} vs {zb})");
}

#[test]
fn an_old_peer_and_the_off_switch_keep_zlib() {
    // nobody registered: everyone gets what the build always sent
    let (a, b) = run(true, false);
    assert!(a.iter().chain(&b).all(|p| !p.0));
    // zstd switched off on the server (MC_CHUNK_CODEC=zlib): a registered player is sent zlib too, byte for byte as an unregistered one
    let (a_off, b_off) = run(false, true);
    assert!(a_off.iter().chain(&b_off).all(|p| !p.0));
    assert_eq!(a_off.iter().map(|p| p.1).collect::<Vec<_>>(), b_off.iter().map(|p| p.1).collect::<Vec<_>>());
    assert_eq!(a.iter().map(|p| p.1).collect::<Vec<_>>(), a_off.iter().map(|p| p.1).collect::<Vec<_>>(), "and the sizes are the old ones");
}

#[test]
fn the_register_message_marks_the_player_and_only_a_list_with_the_channel_does() {
    let mut s = server(true);
    let idx = s.login("c");
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(&["MCRS|Skin", "MCRS|Ench"])));
    s.tick();
    assert!(!s.net().players[idx].zstd_wire, "a list without the channel");
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(&["MCRS|Skin", mc_net::zstd_channel::CHANNEL])));
    s.tick();
    assert!(s.net().players[idx].zstd_wire);
}
