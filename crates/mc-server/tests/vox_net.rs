//! VOX WP-D through the real packet path (queued packet 250 -> `handle_incoming` -> the logs of what the server sent): the `MCRS|Vox` handshake (REGISTER -> Hello, only with the
//! overhaul on), the trader's Offers and Needs after the vanilla window, the Consul's Ledger, the Ledger edits with their permissions (Kings edit, anyone joins, the first claimer is King,
//! invite-only), and the harmless cases (garbage, a Pick without a window, an Inspect of nobody, a village that is not there).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::BlockPos;
use mc_core::entity::Entity;
use mc_core::vox_ext::types::{Prof, VoxVillage, VoxVillager};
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

#[test]
fn hello_only_with_the_overhaul_on_and_the_channel_listed() {
    let mut on = server(true);
    let (a, b) = (join(&mut on, "Rusty"), join(&mut on, "Vanilla"));
    let (fa, fb) = (sent(&mut on, a), sent(&mut on, b));
    register(&mut on, a);
    // (a vanilla client sends no REGISTER at all)
    assert_eq!(messages(&mut on, a, fa), vec![ch::Message::Hello { parts: 0xFF }, ch::Message::Ui { flags: ch::ui::NEED_HINTS | ch::ui::HAPPY_PARTS | ch::ui::PRICE | ch::ui::VILLAGE_WORK }]);
    assert!(messages(&mut on, b, fb).is_empty());
    // a second REGISTER does not say Hello again
    let f2 = sent(&mut on, a);
    register(&mut on, a);
    assert!(messages(&mut on, a, f2).is_empty());

    let mut off = server(false);
    let c = join(&mut off, "Rusty");
    let fc = sent(&mut off, c);
    register(&mut off, c);
    assert!(messages(&mut off, c, fc).is_empty(), "the overhaul off: not one extension byte");
    assert!(!off.net().players[c].vox_registered);
}

#[test]
fn the_first_to_join_is_king_later_ones_are_members_and_invite_only_closes_the_door() {
    let mut s = server(true);
    let (steve, alex) = (join(&mut s, "Steve"), join(&mut s, "Alex"));
    village_here(&mut s, steve);
    s.with_net(|net, w| {
        // Alex stands by the Ledger too
        let (sx, sy, sz) = match w.entity_map.get(&net.players[steve].eid) {
            Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        };
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&net.players[alex].eid) {
            p.base.x = sx;
            p.base.y = sy;
            p.base.z = sz;
        }
    });
    register(&mut s, steve);
    register(&mut s, alex);
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    let got = info_role(&messages(&mut s, steve, from)).expect("a fresh VillageInfo answers the edit");
    assert_eq!((got.0, got.2.clone()), (ch::ROLE_KING, vec!["Steve".to_string()]));
    // Alex joins as a member and may not edit
    let fa = sent(&mut s, alex);
    vox(&mut s, alex, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert_eq!(info_role(&messages(&mut s, alex, fa)).unwrap().0, ch::ROLE_MEMBER);
    let fa = sent(&mut s, alex);
    vox(&mut s, alex, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_RENAME, text: "Alexville".into() });
    assert_eq!(village(&mut s).name, "Oakvale", "a member cannot rename");
    assert!(chats(&mut s, alex, fa).iter().any(|c| c.contains("Only a King")), "and is told why");
    // Steve renames, closes the door; Sam is refused, then added by the King
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_RENAME, text: "Steveton".into() });
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_INVITE_ONLY, text: "1".into() });
    assert_eq!((village(&mut s).name, village(&mut s).invite_only), ("Steveton".to_string(), true));
    let sam = join(&mut s, "Sam");
    register(&mut s, sam);
    s.with_net(|net, w| {
        let (sx, sy, sz) = match w.entity_map.get(&net.players[steve].eid) {
            Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        };
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&net.players[sam].eid) {
            p.base.x = sx;
            p.base.y = sy;
            p.base.z = sz;
        }
    });
    let fs = sent(&mut s, sam);
    vox(&mut s, sam, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert!(chats(&mut s, sam, fs).iter().any(|c| c.contains("invite-only")));
    assert!(!village(&mut s).members.contains(&"Sam".to_string()));
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_ADD_MEMBER, text: "Sam".into() });
    assert!(village(&mut s).members.contains(&"Sam".to_string()));
}

#[test]
fn an_edit_from_afar_or_for_a_village_that_is_not_there_changes_nothing() {
    let mut s = server(true);
    let steve = join(&mut s, "Steve");
    village_here(&mut s, steve);
    register(&mut s, steve);
    // the Ledger is 500 blocks away
    s.with_net(|_, w| {
        w.vox.as_mut().unwrap().villages[0].ledger = Some(BlockPos { x: 500, y: 64, z: 500 });
    });
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert!(village(&mut s).kings.is_empty());
    assert!(chats(&mut s, steve, from).iter().any(|c| c.contains("too far")));
    let from = sent(&mut s, steve);
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 99, op: ch::EDIT_JOIN, text: String::new() });
    vox(&mut s, steve, &ch::Message::VillageEdit { village: 7, op: 250, text: String::new() });
    assert!(messages(&mut s, steve, from).is_empty());
}

#[test]
fn garbage_and_unregistered_senders_are_ignored() {
    let mut s = server(true);
    let (a, b) = (join(&mut s, "Rusty"), join(&mut s, "Vanilla"));
    village_here(&mut s, a);
    register(&mut s, a);
    for payload in [vec![], vec![1], vec![9, 9, 9], vec![1, 3, 5], vec![1, 6, 0, 0], vec![1, 5, 0, 0, 0, 7, 0, 0, 5, 0xFF], vec![0xFF; 40]] {
        let from = sent(&mut s, a);
        send_channel(&mut s, a, ch::CHANNEL, payload);
        assert!(messages(&mut s, a, from).is_empty());
    }
    // a Pick with no window, an Inspect of nobody
    vox(&mut s, a, &ch::Message::Pick { window: 3, offer: 0 });
    vox(&mut s, a, &ch::Message::Inspect { entity: 12345 });
    // a player that never registered: the Join is ignored
    let fb = sent(&mut s, b);
    vox(&mut s, b, &ch::Message::VillageEdit { village: 7, op: ch::EDIT_JOIN, text: String::new() });
    assert!(messages(&mut s, b, fb).is_empty() && village(&mut s).kings.is_empty());
}

#[test]
fn a_trader_window_is_followed_by_its_offers_and_needs_and_a_consul_opens_the_ledger() {
    let mut s = server(true);
    let idx = join(&mut s, "Steve");
    village_here(&mut s, idx);
    register(&mut s, idx);
    let (lib, consul) = s.with_net(|net, w| {
        let eid = net.players[idx].eid;
        let (x, y, z) = match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
            _ => unreachable!(),
        };
        let mut make = |prof: Prof, level: i32, dx: f64| {
            let mut v = w.new_villager(1, x + dx, y, z + 1.0);
            let mut vv = VoxVillager::fresh(1);
            vv.prof = prof;
            vv.level = level;
            vv.need_bits = 0b1;
            v.vil.vox = Some(mc_core::world::vox::share(vv));
            w.add_entity_id(Entity::PathMob(v)).expect("the villager is added")
        };
        (make(Prof::Librarian, 2, 1.0), make(Prof::Consul, 1, -1.0))
    });
    let from = sent(&mut s, idx);
    s.with_net(|net, w| net.open_trader(w, idx, lib));
    s.tick();
    let m = messages(&mut s, idx, from);
    let offers = m.iter().find_map(|m| match m {
        ch::Message::Offers { prof, level, offers, .. } => Some((*prof, *level, offers.len())),
        _ => None,
    });
    assert_eq!(offers.map(|o| (o.0, o.1)), Some((5, 2)), "{m:?}");
    let needs = m.iter().find_map(|m| match m {
        ch::Message::Needs { needs, happiness, .. } => Some((needs.len(), *happiness)),
        _ => None,
    });
    let (rows, happy) = needs.expect("the Needs follow the Offers");
    assert!(rows > 0, "the needs panel has rows");
    assert_eq!(happy, 60, "the village's happiness (the villager stands by the Ledger)");
    // alpha 4 (A4-1): the price breakdown follows, one row for each offer, each adding up to its price; no Happy yet (no dawn has counted)
    let price = m.iter().find_map(|m| match m {
        ch::Message::Price { rows, parts, .. } => Some((rows.clone(), *parts)),
        _ => None,
    });
    let (price_rows, parts) = price.expect("the Price follows the Offers");
    assert_eq!(price_rows.len(), offers.map_or(0, |o| o.2));
    assert_ne!(parts.who, ch::who::MEMBER, "the player is no member of the village");
    for r in &price_rows {
        let sum = i32::from(r.base) * 10 + i32::from(r.size) + i32::from(r.happy) + i32::from(r.clamp) + i32::from(r.stranger);
        assert_eq!(sum, i32::from(r.shown) * 10);
    }
    assert!(!m.iter().any(|m| matches!(m, ch::Message::Happy { .. })), "a village nobody counted yet has no split");
    // the Consul opens the Ledger and no trader window
    s.with_net(|net, _| net.players[idx].open_id = 0);
    let from = sent(&mut s, idx);
    s.with_net(|net, w| net.open_trader(w, idx, consul));
    s.tick();
    let m = messages(&mut s, idx, from);
    assert!(m.iter().any(|m| matches!(m, ch::Message::VillageInfo { village: 7, role: ch::ROLE_STRANGER, .. })), "{m:?}");
    assert!(!m.iter().any(|m| matches!(m, ch::Message::Offers { .. })));
    assert_eq!(s.net().players[idx].open_id, 0, "no window");
}

/// A player's feet and a Ledger block two cells east of them.
fn ledger_beside(server: &mut Server, idx: usize) -> (i32, i32, i32) {
    server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        let (x, y, z) = match w.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.base.x.floor() as i32 + 2, p.base.y.floor() as i32, p.base.z.floor() as i32),
            _ => panic!("the player is in the world"),
        };
        assert!(w.set_block_with_metadata(x, y, z, 218, 0, 3));
        (x, y, z)
    })
}

fn setups(m: &[ch::Message]) -> Vec<(bool, bool, i16, u8)> {
    m.iter()
        .filter_map(|m| match m {
            ch::Message::SetupStatus { reply, inside, distance, consul, .. } => Some((*reply, *inside, *distance, *consul)),
            _ => None,
        })
        .collect()
}

/// A Ledger outside every village: a client with the setup channel gets the status (why it is not set up) and no chat line, any other client the chat line; the
/// open screen's asks are answered (rate limited, within reach, only for a Ledger block) and a set up Ledger answers with the village.
#[test]
fn an_unset_ledger_sends_its_setup_status_to_a_client_that_has_the_screen() {
    let mut s = server(true);
    let (a, b) = (join(&mut s, "Steve"), join(&mut s, "Alex"));
    send_channel(&mut s, a, ch::REGISTER, mc_net::ench_channel::register_list(&[ch::CHANNEL, ch::SETUP_CHANNEL]));
    register(&mut s, b);
    let pos = ledger_beside(&mut s, a);
    // the right-click: the screen for Steve, the chat line for Alex (an older client)
    let (fa, fb) = (sent(&mut s, a), sent(&mut s, b));
    s.with_net(|net, w| {
        net.vox_open_ledger_block(w, a, pos);
        net.vox_open_ledger_block(w, b, pos);
    });
    s.tick();
    let m = messages(&mut s, a, fa);
    assert_eq!(setups(&m), vec![(false, false, -1, ch::setup_consul::NONE)], "{m:?}");
    assert!(chats(&mut s, a, fa).is_empty(), "no chat spam");
    assert!(setups(&messages(&mut s, b, fb)).is_empty());
    assert_eq!(chats(&mut s, b, fb).len(), 1, "the old chat line stays for a client without the screen");
    // the screen asks: answered with reply = true; asks in the same few ticks are dropped
    for _ in 0..6 {
        s.tick();
    }
    let f = sent(&mut s, a);
    let ask = ch::Message::SetupAsk { x: pos.0, y: pos.1, z: pos.2 };
    vox(&mut s, a, &ask);
    vox(&mut s, a, &ask);
    let answers = setups(&messages(&mut s, a, f));
    assert_eq!(answers.len(), 1, "one answer for two asks in a row");
    assert!(answers.iter().all(|x| x.0));
    // an ask for a cell that is no Ledger, or from a client without the channel, is not answered
    for _ in 0..6 {
        s.tick();
    }
    let f = sent(&mut s, a);
    vox(&mut s, a, &ch::Message::SetupAsk { x: pos.0, y: pos.1 + 1, z: pos.2 });
    assert!(messages(&mut s, a, f).is_empty());
    let fb = sent(&mut s, b);
    vox(&mut s, b, &ask);
    assert!(messages(&mut s, b, fb).is_empty());
    // the Ledger is set up in the meantime: the ask is answered with the village's own UI
    s.with_net(|_, w| w.vox.as_mut().unwrap().villages.push(VoxVillage { id: 7, ledger: Some(BlockPos { x: pos.0, y: pos.1, z: pos.2 }), ..Default::default() }));
    for _ in 0..6 {
        s.tick();
    }
    let f = sent(&mut s, a);
    vox(&mut s, a, &ask);
    let m = messages(&mut s, a, f);
    assert!(m.iter().any(|m| matches!(m, ch::Message::VillageInfo { village: 7, .. })) && setups(&m).is_empty(), "{m:?}");
}
