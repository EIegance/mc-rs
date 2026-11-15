//! Server abuse audit 2 (2026-11-15) regression tests through the real packet path: the `MCRS|Ids` level never lowers (#2), the network-id index agrees with a scan of the
//! entities (#3), and a stranger's village edit gets one line and no VillageInfo, at most once per 5 ticks, with `server-hardening` on (#4).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::BlockPos;
use mc_core::entity::Entity;
use mc_core::vox_ext::types::VoxVillage;
use mc_core::vox_ext::{VoxConfig, VoxWorld};
use mc_net::packets::CustomPayload;
use mc_net::vox_channel as ch;
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;
use std::sync::Arc;

fn server(vox: bool) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world.live_seed = Some(0x5EED_1234);
    if vox {
        world.vox = Some(Box::new(VoxWorld::new(Arc::new(VoxConfig::default()))));
    }
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn send_channel(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
    server.tick();
}

fn vox(server: &mut Server, idx: usize, m: &ch::Message) {
    send_channel(server, idx, ch::CHANNEL, ch::encode(m).unwrap());
}

fn register(server: &mut Server, idx: usize) {
    send_channel(server, idx, ch::REGISTER, mc_net::ench_channel::register_list(&["MCRS|Skin", ch::CHANNEL]));
}

fn parse<P: Packet + Default>(body: &[u8]) -> P {
    let mut p = P::default();
    p.read(&mut In::new(body)).expect("a well-formed packet");
    p
}

fn sent(server: &mut Server, idx: usize) -> usize {
    server.net().players[idx].sent.len()
}

/// The `MCRS|Vox` messages sent to the player from `from` on.
fn messages(server: &mut Server, idx: usize, from: usize) -> Vec<ch::Message> {
    server.net().players[idx].sent[from..]
        .iter()
        .filter(|s| s.id == 250)
        .filter_map(|s| {
            let p: CustomPayload = parse(s.bytes.as_ref().expect("kept"));
            (p.channel.to_string_lossy() == ch::CHANNEL).then(|| ch::decode(p.data.as_deref().unwrap()).expect("a well-formed message"))
        })
        .collect()
}

fn chats(server: &mut Server, idx: usize, from: usize) -> Vec<String> {
    server.net().players[idx].sent[from..].iter().filter(|s| s.id == 3).map(|s| parse::<mc_net::packets_gen::ChatMessage>(s.bytes.as_ref().unwrap()).message.to_string_lossy()).collect()
}

fn join(server: &mut Server, name: &str) -> usize {
    let idx = server.login(name);
    for _ in 0..3 {
        server.tick();
    }
    idx
}

/// A village with a Ledger at the player's feet (village id 7).
fn village_here(server: &mut Server, idx: usize) {
    server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        let (x, y, z) = match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
            _ => panic!("the player is in the world"),
        };
        w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 7, name: "Oakvale".into(), ledger: Some(BlockPos { x, y, z }), happiness: 60, ..Default::default() });
    });
}

fn village(server: &mut Server) -> VoxVillage {
    server.with_net(|_, w| w.vox.as_ref().unwrap().villages[0].clone())
}

fn info_role(m: &[ch::Message]) -> Option<(u8, bool, Vec<String>, Vec<String>)> {
    m.iter().rev().find_map(|m| match m {
        ch::Message::VillageInfo { role, invite_only, kings, members, .. } => Some((*role, *invite_only, kings.clone(), members.clone())),
        _ => None,
    })
}


fn ids(server: &mut Server, idx: usize, level: u32) {
    send_channel(server, idx, mc_net::ids_channel::CHANNEL, mc_net::ids_channel::encode(level));
}

#[test]
fn the_ids_level_is_never_lowered_so_toggling_it_costs_nothing() {
    let mut s = server(false);
    let p = join(&mut s, "Toggler");
    ids(&mut s, p, 0);
    ids(&mut s, p, u32::MAX);
    for i in 0..40 {
        ids(&mut s, p, if i % 2 == 0 { 0 } else { u32::MAX });
        // (a lower level would be a rise again at the next message: a rescan of every chunk of the player)
        assert_eq!(s.net().players[p].fb_level, u32::MAX, "toggle {i}");
    }
    assert_eq!(s.net().players[p].fb_announced, Some(u32::MAX));
}

#[test]
fn the_network_id_index_finds_what_a_scan_of_the_entities_finds() {
    let mut s = server(false);
    let (a, b) = (join(&mut s, "Alpha"), join(&mut s, "Beta"));
    let (ea, na, nb) = (s.net().players[a].eid, s.net().players[a].network_id, s.net().players[b].network_id);
    let item_nid = s.with_net(|_, w| {
        let (px, py, pz) = match w.entity_map.get(&ea) {
            Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        };
        let item = mc_core::entity::ItemEntity::new(px, py + 1.0, pz, mc_core::item::ItemStack::new(1, 1, 0));
        let id = w.add_entity_id(Entity::Item(item)).expect("the item is added");
        let nid = w.entity_map[&id].base().network_id;
        for e in w.entity_order.clone() {
            let nid = w.entity_map[&e].base().network_id;
            let scan = w.entity_order.iter().copied().find(|i| w.entity_map.get(i).is_some_and(|x| x.base().network_id == nid));
            assert_eq!(w.entity_by_network_id(nid), scan);
        }
        assert_eq!(w.entity_by_network_id(na), Some(ea));
        assert_eq!(w.entity_by_network_id(nid), Some(id));
        assert_eq!(w.entity_by_network_id(1_000_000), None, "an id that does not exist");
        assert_ne!(na, nb);
        w.entity_map.get_mut(&id).expect("the item").base_mut().removed = true;
        nid
    });
    // (the tick takes a removed entity out of the world, the tracker included)
    s.tick();
    s.with_net(|_, w| assert_eq!(w.entity_by_network_id(item_nid), None, "a removed entity is gone from the index"));
}

#[test]
fn a_strangers_edit_from_afar_is_answered_by_a_line_only_and_edits_come_once_per_five_ticks() {
    let mut s = server(true);
    s.net().hardening = true;
    let steve = join(&mut s, "Steve");
    village_here(&mut s, steve);
    register(&mut s, steve);
    // the Ledger is 500 blocks away: no VillageInfo, no Happy message, one chat line
    s.with_net(|_, w| w.vox.as_mut().unwrap().villages[0].ledger = Some(BlockPos { x: 500, y: 64, z: 500 }));
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert!(info_role(&messages(&mut s, steve, from)).is_none(), "no village state for a refused edit from afar");
    assert!(chats(&mut s, steve, from).iter().any(|c| c.contains("too far")));
    // five ticks later the next one is taken; two in a row are not
    for _ in 0..5 {
        s.tick();
    }
    s.with_net(|net, w| {
        let (x, y, z) = match w.entity_map.get(&net.players[steve].eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
            _ => unreachable!(),
        };
        w.vox.as_mut().unwrap().villages[0].ledger = Some(BlockPos { x, y, z });
    });
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert!(info_role(&messages(&mut s, steve, from)).is_some(), "the edit after the gap is answered");
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_RENAME, text: "Quick".into() });
    assert!(info_role(&messages(&mut s, steve, from)).is_none(), "a second edit within 5 ticks is dropped");
    assert_ne!(village(&mut s).name, "Quick");
}
