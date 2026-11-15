//! Regressions of the fallbacks bug audit of 2026-11-15 through the server: the level a client's `REGISTER` makes (#3), a creative inventory that sends stand-ins back (#4), a
//! creative move of an item of a newer build (#5), and an item of a newer build used in the air (#2).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::fallback;
use mc_core::item::ItemStack;
use mc_net::packets::CustomPayload;
use mc_net::{JString, Out, Packet};
use mc_server::Server;

const STONECUTTER: i32 = 200;
/// An item id no build of ours registers (a newer build's).
const NOT_AN_ITEM: i32 = 3000;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn register(server: &mut Server, idx: usize, channels: &[&str]) {
    let data = mc_net::ench_channel::register_list(channels);
    let pk = CustomPayload { channel: JString::from("REGISTER"), size: data.len() as i32, data: Some(data) };
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&pk));
}

/// Packet 107 by hand (`Packet.writeItem` of an unregistered id would not encode).
fn slot_packet(slot: i32, item: Option<(i32, i32, i32)>) -> Vec<u8> {
    let mut bytes = vec![107];
    bytes.extend((slot as i16).to_be_bytes());
    match item {
        None => bytes.extend((-1i16).to_be_bytes()),
        Some((id, size, damage)) => {
            bytes.extend((id as i16).to_be_bytes());
            bytes.push(size as u8);
            bytes.extend((damage as i16).to_be_bytes());
            bytes.extend((-1i16).to_be_bytes());
        }
    }
    bytes
}

/// Packet 15 with no target (face 255): a right click in the air with the held item.
fn use_in_air(item: (i32, i32, i32)) -> Vec<u8> {
    let mut bytes = vec![15];
    bytes.extend((-1i32).to_be_bytes());
    bytes.push(255);
    bytes.extend((-1i32).to_be_bytes());
    bytes.push(255);
    bytes.extend((item.0 as i16).to_be_bytes());
    bytes.push(item.1 as u8);
    bytes.extend((item.2 as i16).to_be_bytes());
    bytes.extend((-1i16).to_be_bytes());
    bytes.extend([0, 0, 0]);
    bytes
}

fn slot_of(server: &mut Server, idx: usize, k: usize) -> Option<(i32, i32, i32)> {
    server.with_net(|net, w| match w.entity_map.get(&net.players[idx].eid) {
        Some(Entity::Player(p)) => mc_core::menu::slot_of(&p.inventory, &p.menu, k).map(|s| (s.id, s.size, s.metadata)),
        _ => panic!("the player"),
    })
}

fn put_hotbar(server: &mut Server, idx: usize, slot: usize, stack: ItemStack) {
    server.with_net(|net, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&net.players[idx].eid) {
            p.inventory.items[slot] = Some(stack);
        }
    });
}

fn creative(server: &mut Server, idx: usize) {
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, 1);
    server.tick();
}

fn send(server: &mut Server, idx: usize, packets: Vec<Vec<u8>>) {
    let t = server.net().ticks + 1;
    for p in packets {
        server.queue_incoming(idx, t, p);
    }
    server.tick();
}

/// Audit #3: `MCRS|Ext` alone is a Rust client from before the VOX blocks (206..=218): it is level 0, never the legacy level that knows them; with `MCRS|Vox` too it is legacy.
#[test]
fn a_client_with_ext_but_without_vox_is_not_the_legacy_level() {
    let mut server = server();
    let early = server.login("early");
    let legacy = server.login("legacy");
    register(&mut server, early, &[mc_net::ext_channel::CHANNEL]);
    register(&mut server, legacy, &[mc_net::ext_channel::CHANNEL, mc_net::vox_channel::CHANNEL]);
    for _ in 0..3 {
        server.tick();
    }
    assert_eq!(server.net().players[early].fb_level, fallback::VANILLA_LEVEL);
    assert_eq!(server.net().players[legacy].fb_level, fallback::LEGACY_LEVEL);
}

/// Audit #4: a vanilla client moves an item it was sent as a stand-in in its creative inventory (a clear, then a set of the stand-in): the server keeps the real item.
#[test]
fn a_creative_move_of_a_stand_in_keeps_the_real_item() {
    let mut server = server();
    let idx = server.login("creator");
    creative(&mut server, idx);
    let fallback::ItemFor::As { id, damage, .. } = fallback::item_for(STONECUTTER, 0, fallback::VANILLA_LEVEL) else { panic!("the stonecutter has a stand-in") };
    put_hotbar(&mut server, idx, 0, ItemStack::new(STONECUTTER, 3, 0));
    assert_eq!(slot_of(&mut server, idx, 36), Some((STONECUTTER, 3, 0)));
    // the client holds the stand-in; moving it clears slot 36 and sets 37
    send(&mut server, idx, vec![slot_packet(36, None), slot_packet(37, Some((id, 3, damage)))]);
    assert_eq!(slot_of(&mut server, idx, 36), None);
    assert_eq!(slot_of(&mut server, idx, 37), Some((STONECUTTER, 3, 0)), "the real stack, not its stand-in");
    // the same stand-in picked from the creative tabs (nothing was cleared for it) is the plain item
    send(&mut server, idx, vec![slot_packet(38, Some((id, 3, damage)))]);
    assert_eq!(slot_of(&mut server, idx, 38), Some((id, 3, damage)));
}

/// Audit #5: a creative player of a build that has no such item moves an item of a newer build (a clear, then a set): it is not deleted.
#[test]
fn a_creative_move_of_an_item_of_a_newer_build_is_not_deleted() {
    let mut server = server();
    let idx = server.login("creator");
    register(&mut server, idx, &[mc_net::ext_channel::CHANNEL, mc_net::vox_channel::CHANNEL, mc_net::ids_channel::CHANNEL]);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&CustomPayload {
        channel: JString::from(mc_net::ids_channel::CHANNEL),
        size: 5,
        data: Some(mc_net::ids_channel::encode(fallback::FLOOR_LEVEL)),
    }));
    creative(&mut server, idx);
    put_hotbar(&mut server, idx, 0, ItemStack::new(NOT_AN_ITEM, 2, 5));
    send(&mut server, idx, vec![slot_packet(36, None), slot_packet(37, Some((NOT_AN_ITEM, 2, 5)))]);
    assert_eq!(slot_of(&mut server, idx, 36), None);
    assert_eq!(slot_of(&mut server, idx, 37), Some((NOT_AN_ITEM, 2, 5)), "the item survives the move");
}

/// Audit #2: right-clicking the air with an item of a newer build does nothing: no panic, no kick, the stack stays.
#[test]
fn an_item_of_a_newer_build_used_in_the_air_does_nothing() {
    let mut server = server();
    let idx = server.login("holder");
    for _ in 0..3 {
        server.tick();
    }
    put_hotbar(&mut server, idx, 0, ItemStack::new(NOT_AN_ITEM, 2, 0));
    send(&mut server, idx, vec![use_in_air((NOT_AN_ITEM, 2, 0))]);
    assert_eq!(server.net().players.len(), 1, "never a kick");
    assert_eq!(slot_of(&mut server, idx, 36), Some((NOT_AN_ITEM, 2, 0)));
}
