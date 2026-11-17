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
        // (an edit's answer is a VillageRefresh, sync audit 1116)
        ch::Message::VillageRefresh(i) => match &**i {
            ch::Message::VillageInfo { role, invite_only, kings, members, .. } => Some((*role, *invite_only, kings.clone(), members.clone())),
            _ => None,
        },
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
    // the Ledger is 500 blocks away: one chat line, and (sync audit 1116 #2, refused edits too, hardened too) the village's state as a refresh to the sender that asked;
    // no Happy message and no VillageInfo
    s.with_net(|_, w| w.vox.as_mut().unwrap().villages[0].ledger = Some(BlockPos { x: 500, y: 64, z: 500 }));
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    let far = messages(&mut s, steve, from);
    assert!(!far.iter().any(|m| matches!(m, ch::Message::VillageInfo { .. })), "no VillageInfo for a refused edit from afar");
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

/// Desync audit 1115 #2: a chunk resent whole when the client's level rises is followed by its block entity packets (the client's full-chunk apply wipes them).
#[test]
fn a_chunk_resent_on_a_level_rise_brings_its_sign_again() {
    let mut s = server(false);
    let p = s.login("Joiner");
    for _ in 0..200 {
        s.tick();
        if s.net().players[p].pending_chunks.is_empty() {
            break;
        }
    }
    assert!(s.net().players[p].pending_chunks.is_empty(), "the chunks went out");
    let foreign = 241;
    assert_ne!(mc_core::fallback::block_for(foreign, 0, 0), (foreign, 0), "a stand-in at level 0");
    let eid = s.net().players[p].eid;
    let (cx, cz) = s.with_net(|_, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(e)) => ((e.base.x.floor() as i32) >> 4, (e.base.z.floor() as i32) >> 4),
        _ => unreachable!(),
    });
    let t = s.net().ticks + 1;
    s.world_edit_at(t, |w| {
        for y in 100..102 {
            for dx in 0..16 {
                for dz in 0..16 {
                    w.set_block_with_metadata(cx * 16 + dx, y, cz * 16 + dz, foreign, 0, 2);
                }
            }
        }
        w.set_block_with_metadata(cx * 16 + 3, 70, cz * 16 + 3, 63, 4, 3);
    });
    s.tick();
    let before = sent(&mut s, p);
    assert_eq!(s.net().players[p].fb_level, mc_core::fallback::VANILLA_LEVEL, "a client that announced nothing");
    ids(&mut s, p, u32::MAX);
    let got: Vec<u8> = s.net().players[p].sent.iter().skip(before).map(|x| x.id).collect();
    let chunk = got.iter().position(|&id| id == 51).expect("the chunk goes whole (more than 256 stand-ins)");
    assert!(got[chunk..].contains(&130), "the sign's packet follows the resent chunk: {got:?}");
}
