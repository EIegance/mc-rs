//! SPAWN-SONAR SN-2 through the server: a ping asked for by a Sonar block is scanned over several ticks (never more than the budget a tick, never loading a chunk) and
//! sent on `MCRS|Sonar` to the players near the block; no cooldown; the switch off is inert; a recipient that leaves mid-scan does no harm.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::block_entity::BlockEntity;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_core::sonar;
use mc_net::packets::CustomPayload;
use mc_net::sonar_channel::{self as ch, Msg};
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;

fn server() -> Server {
    sonar::set_active(true);
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().keep_bytes_up_to = 1 << 20;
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

/// The client lists `MCRS|Sonar` in a `REGISTER` (as the Rust client does).
fn register(server: &mut Server, idx: usize) {
    let data = mc_net::ench_channel::register_list(&[ch::CHANNEL]);
    let pk = CustomPayload { channel: JString::from("REGISTER"), size: data.len() as i32, data: Some(data) };
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&pk));
    server.tick();
}

fn pos_of(server: &mut Server, idx: usize) -> (i32, i32, i32) {
    server.with_net(|net, world| match world.entity_map.get(&net.players[idx].eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the world"),
    })
}

/// The Sonar messages a player was sent from packet number `from` on.
fn messages(server: &mut Server, idx: usize, from: usize) -> Vec<Msg> {
    let mut out = Vec::new();
    for s in &server.net().players[idx].sent[from..] {
        if s.id != 250 {
            continue;
        }
        let mut pk = CustomPayload::default();
        pk.read(&mut In::new(s.bytes.as_ref().expect("kept"))).expect("a custom payload");
        if pk.channel.to_string() == ch::CHANNEL {
            out.push(ch::decode(pk.data.as_ref().expect("data")).expect("a decodable message"));
        }
    }
    out
}

fn sent(server: &mut Server, idx: usize) -> usize {
    server.net().players[idx].sent.len()
}

/// A world with one player, a Sonar with fuel three blocks away and a sealed cave far below it.
fn setup() -> (Server, usize, (i32, i32, i32)) {
    let mut server = server();
    let idx = server.login("near");
    for _ in 0..3 {
        server.tick();
    }
    register(&mut server, idx);
    let (px, py, pz) = pos_of(&mut server, idx);
    let at = (px + 3, py, pz);
    server.with_net(|_, w| {
        for x in px - 1..=px + 1 {
            for y in 30..=32 {
                for z in pz - 1..=pz + 1 {
                    w.set_block_with_metadata(x, y, z, 0, 0, 3);
                }
            }
        }
        w.set_block_with_metadata(at.0, at.1, at.2, sonar::SONAR, 0, 3);
        if let Some(BlockEntity::Sonar(s)) = w.get_block_entity(at.0, at.1, at.2) {
            s.fuel = Some(ItemStack::new(sonar::REDSTONE, 5, 0));
        } else {
            panic!("a Sonar has its block entity");
        }
    });
    server.tick();
    (server, idx, at)
}

fn ping(server: &mut Server, at: (i32, i32, i32)) {
    server.with_net(|_, w| w.sonar_trigger(at.0, at.1, at.2));
}

fn columns() -> usize {
    sonar::chunk_order((0, 0, 0), sonar::RADIUS).len()
}

#[test]
fn a_ping_is_scanned_over_ticks_and_sent_in_order_to_the_near_player() {
    let (mut server, idx, at) = setup();
    let loaded_before = server.with_net(|_, w| w.loaded_chunk_count());
    let from = sent(&mut server, idx);
    ping(&mut server, at);
    let mut ticks = 0;
    loop {
        server.tick();
        ticks += 1;
        // never more cells than the budget a tick (a stack is read whole: at most its height over)
        let progress = server.net().sonar.jobs.first().map(|j| (j.progress(), j.used));
        if let Some(((_, total), used)) = progress {
            assert!(used <= ticks as i64 * (mc_server::sonar::CELLS_PER_TICK + 300), "{used} cells after {ticks} ticks");
            assert!(total > 100);
        }
        if messages(&mut server, idx, from).iter().any(|m| matches!(m, Msg::End { .. })) || ticks > 800 {
            break;
        }
    }
    let msgs = messages(&mut server, idx, from);
    let Some(Msg::Begin { id, x, y, z, radius, ring_ms, show_ms }) = msgs.first().cloned() else { panic!("Begin first: {msgs:?}") };
    assert_eq!((x, y, z, radius), (at.0, at.1, at.2, 128));
    assert!(ring_ms > 0 && show_ms > ring_ms);
    let end = msgs.last().cloned();
    let Some(Msg::End { id: end_id, bins, skipped }) = end else { panic!("End last: {msgs:?}") };
    assert_eq!(end_id, id);
    assert!(usize::from(skipped) <= columns(), "skipped columns are counted, never generated");
    assert!(ticks > 5 && ticks <= 800, "the job is spread over ticks, took {ticks}");
    // Blobs, then Pockets, between
    let kinds: Vec<u8> = msgs
        .iter()
        .map(|m| match m {
            Msg::Begin { .. } => 0,
            Msg::Blobs { .. } => 1,
            Msg::Pockets { .. } => 2,
            Msg::End { .. } => 3,
        })
        .collect();
    assert!(kinds.windows(2).all(|p| p[0] <= p[1]), "{kinds:?}");
    // every message is small: a few KB, never the channel's limit
    for m in &msgs {
        let n = ch::encode(m).expect("encodes").len();
        assert!(n <= 8 * 1024, "{n} bytes in one message");
        if let Msg::Blobs { blobs, .. } = m {
            assert!(blobs.len() <= mc_server::sonar::BLOBS_PER_MSG);
        }
    }
    let blobs: Vec<ch::Blob> = msgs.iter().filter_map(|m| if let Msg::Blobs { id: i, blobs, .. } = m { assert_eq!(*i, id); Some(blobs.clone()) } else { None }).flatten().collect();
    assert_eq!(blobs.len(), usize::from(bins));
    // the carved cave (y 30..32 under the player, 3 blocks west of the sonar) is in there
    let want_by = (30 - at.1).div_euclid(4) as i8;
    assert!(blobs.iter().any(|b| b.bx == -1 && b.by == want_by), "a blob for the cave: {blobs:?}");
    let pockets = msgs.iter().find_map(|m| if let Msg::Pockets { weights, .. } = m { Some(weights.clone()) } else { None }).expect("a Pockets message");
    assert!(blobs.iter().all(|b| usize::from(b.pocket) < pockets.len()) && pockets.iter().all(|&w| w > 0));
    // the scan loaded nothing
    assert_eq!(server.with_net(|_, w| w.loaded_chunk_count()), loaded_before, "the scan generated and loaded no chunk");
    assert!(server.net().sonar.jobs.is_empty(), "the job is done");
}

#[test]
fn there_is_no_cooldown_and_a_burning_dust_is_not_used_twice() {
    let (mut server, idx, at) = setup();
    let from = sent(&mut server, idx);
    ping(&mut server, at);
    // a second request while the first scan runs is not a second scan
    server.tick();
    ping(&mut server, at);
    server.tick();
    assert_eq!(server.net().sonar.jobs.len(), 1, "the second request was dropped while the first ran");
    let first = server.net().sonar.jobs[0].id;
    let ends = |server: &mut Server| messages(server, idx, from).iter().filter(|m| matches!(m, Msg::End { .. })).count();
    for _ in 0..800 {
        if ends(&mut server) >= 1 {
            break;
        }
        server.tick();
    }
    assert_eq!(ends(&mut server), 1, "the first scan ended");
    // no cooldown: the next request scans at once
    ping(&mut server, at);
    server.tick();
    let second = server.net().sonar.jobs.iter().map(|j| j.id).max().expect("a second scan runs");
    assert_ne!(first, second);
    let msgs = messages(&mut server, idx, from);
    let ids: Vec<u16> = msgs.iter().filter_map(|m| if let Msg::Begin { id, .. } = m { Some(*id) } else { None }).collect();
    assert!(ids.len() >= 2 && ids[0] == first, "two scans began (the Sonar may also re-ping on its own): {ids:?}");
    let fuel = server.with_net(|_, w| match w.get_block_entity(at.0, at.1, at.2) {
        Some(BlockEntity::Sonar(s)) => (s.fuel.as_ref().map_or(0, |f| f.size), s.burn > 0),
        other => panic!("{other:?}"),
    });
    assert_eq!(fuel, (4, true), "one dust lights the projection, every ping inside it is free");
}

#[test]
fn a_far_player_gets_nothing_and_with_nobody_near_nothing_is_scanned() {
    let (mut server, idx, at) = setup();
    let far = server.login("far");
    for _ in 0..2 {
        server.tick();
    }
    register(&mut server, far);
    let (from_near, from_far) = (sent(&mut server, idx), sent(&mut server, far));
    // 400 blocks away for the tick of the ping: outside the radius + 32
    let home = pos_of(&mut server, far);
    server.with_net(|net, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&net.players[far].eid) {
            p.base.x += 400.0;
        }
    });
    ping(&mut server, at);
    server.tick();
    server.with_net(|net, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&net.players[far].eid) {
            p.base.x = f64::from(home.0) + 0.5;
        }
    });
    for _ in 0..60 {
        server.tick();
    }
    assert!(messages(&mut server, far, from_far).is_empty(), "the far player sees nothing");
    assert!(messages(&mut server, idx, from_near).iter().any(|m| matches!(m, Msg::Begin { .. })), "the near one does");
    // nobody near: no job at all (the scan of the first ping ends first)
    for _ in 0..900 {
        if server.net().sonar.jobs.is_empty() {
            break;
        }
        server.tick();
    }
    assert!(server.net().sonar.jobs.is_empty(), "the first scan ended");
    let conns: Vec<u32> = server.net().players.iter().map(|p| p.conn).collect();
    for conn in conns {
        server.disconnect_conn(conn, "bye");
    }
    ping(&mut server, at);
    server.tick();
    assert!(server.net().sonar.jobs.is_empty());
}

#[test]
fn a_recipient_that_leaves_mid_scan_does_no_harm() {
    let (mut server, idx, at) = setup();
    let other = server.login("stays");
    for _ in 0..2 {
        server.tick();
    }
    register(&mut server, other);
    let from = sent(&mut server, other);
    ping(&mut server, at);
    server.tick();
    assert_eq!(server.net().sonar.jobs.len(), 1, "a scan runs");
    let conn = server.net().players[idx].conn;
    server.disconnect_conn(conn, "bye");
    let other = server.net().players.iter().position(|p| p.name == "stays").expect("the other player is still there");
    for _ in 0..800 {
        server.tick();
        if messages(&mut server, other, from).iter().any(|m| matches!(m, Msg::End { .. })) {
            break;
        }
    }
    assert!(messages(&mut server, other, from).iter().any(|m| matches!(m, Msg::End { .. })), "the one that stays gets the end");
}

#[test]
fn with_the_switch_off_nothing_is_asked_for_scanned_or_sent() {
    let (mut server, idx, at) = setup();
    let from = sent(&mut server, idx);
    sonar::scoped(false, || {
        ping(&mut server, at);
        // even a request that is already queued is dropped and no job starts
        server.with_net(|_, w| w.sonar_requests.push(at));
        for _ in 0..40 {
            server.tick();
        }
    });
    assert!(messages(&mut server, idx, from).is_empty());
    assert!(server.net().sonar.jobs.is_empty());
    assert!(server.with_net(|_, w| w.sonar_requests.is_empty()));
}

// ---------------------------------------------------------------------------------------------------------------- who is sent what

/// The packets of one id a player was sent from packet number `from` on.
fn packets_of(server: &mut Server, idx: usize, from: usize, id: u8) -> Vec<Vec<u8>> {
    server.net().players[idx].sent[from..].iter().filter(|s| s.id == id).map(|s| s.bytes.clone().expect("kept")).collect()
}

#[test]
fn a_client_that_did_not_register_the_channel_gets_no_ping_and_nothing_is_scanned_for_it() {
    let mut server = server();
    let old = server.login("old");
    for _ in 0..4 {
        server.tick();
    }
    let (px, py, pz) = pos_of(&mut server, old);
    let at = (px + 3, py, pz);
    server.with_net(|_, w| {
        w.set_block_with_metadata(at.0, at.1, at.2, sonar::SONAR, 0, 3);
        if let Some(BlockEntity::Sonar(s)) = w.get_block_entity(at.0, at.1, at.2) {
            s.fuel = Some(ItemStack::new(sonar::REDSTONE, 3, 0));
        }
    });
    let from = sent(&mut server, old);
    ping(&mut server, at);
    for _ in 0..30 {
        server.tick();
    }
    assert!(server.net().sonar.jobs.is_empty(), "nobody that can read a ping is near: no scan");
    assert!(messages(&mut server, old, from).is_empty(), "not one byte of the channel");
    // a registered player joining later starts the scan
    let new = server.login("new");
    for _ in 0..3 {
        server.tick();
    }
    register(&mut server, new);
    ping(&mut server, at);
    server.tick();
    assert_eq!(server.net().sonar.jobs.len(), 1);
    let from_old = sent(&mut server, old);
    for _ in 0..5 {
        server.tick();
    }
    assert!(messages(&mut server, old, from_old).is_empty(), "the old client still gets nothing while the registered one is sent the ping");
}

#[test]
fn a_client_without_the_channel_is_sent_a_note_block_for_the_sonar_and_a_registered_one_the_sonar() {
    let mut server = server();
    let old = server.login("old");
    let new = server.login("new");
    for _ in 0..4 {
        server.tick();
    }
    register(&mut server, new);
    let (px, py, pz) = pos_of(&mut server, old);
    let at = (px + 2, py, pz + 2);
    let (from_old, from_new) = (sent(&mut server, old), sent(&mut server, new));
    server.with_net(|_, w| {
        w.set_block_with_metadata(at.0, at.1, at.2, sonar::SONAR, 0, 3);
    });
    for _ in 0..3 {
        server.tick();
    }
    // the block change (53) or the section update (52): the id the client reads
    let block_of = |server: &mut Server, idx: usize, from: usize| -> Vec<i32> {
        let mut v: Vec<i32> = packets_of(server, idx, from, 53).iter().filter(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) == at.0).map(|b| i32::from(u16::from_be_bytes([b[9], b[10]]))).collect();
        for b in packets_of(server, idx, from, 52) {
            let n = usize::from(u16::from_be_bytes([b[8], b[9]]));
            for k in 0..n {
                v.push(i32::from(u16::from_be_bytes([b[14 + k * 4 + 2], b[14 + k * 4 + 3]]) >> 4));
            }
        }
        v
    };
    let (old_ids, new_ids) = (block_of(&mut server, old, from_old), block_of(&mut server, new, from_new));
    assert!(old_ids.contains(&25) && !old_ids.contains(&sonar::SONAR), "the old client: a note block: {old_ids:?}");
    assert!(new_ids.contains(&sonar::SONAR) && !new_ids.contains(&25), "the registered client: the Sonar: {new_ids:?}");
}

/// The block ids of every chunk packet a player was sent (51 and 56), by section, as the low bytes.
fn chunk_ids(server: &mut Server, idx: usize) -> Vec<u8> {
    use mc_net::packets::{WorldChunk, WorldChunks};
    let mut ids = Vec::new();
    let all: Vec<(u8, Vec<u8>)> = server.net().players[idx].sent.iter().filter(|s| s.id == 51 || s.id == 56).map(|s| (s.id, s.bytes.clone().expect("kept"))).collect();
    for (id, body) in all {
        if id == 51 {
            let mut p = WorldChunk::default();
            p.read(&mut In::new(&body)).expect("a chunk");
            let n = (p.sectionsWithData as u16).count_ones() as usize;
            ids.extend_from_slice(&p.data.expect("data")[..4096 * n]);
        } else {
            let mut p = WorldChunks::default();
            p.read(&mut In::new(&body)).expect("chunks");
            for (k, d) in p.data.expect("data").into_iter().enumerate() {
                let n = (p.sections.as_ref().unwrap()[k] as u16).count_ones() as usize;
                ids.extend_from_slice(&d.expect("data")[..4096 * n]);
            }
        }
    }
    ids
}

#[test]
fn the_chunks_of_a_client_without_the_channel_hold_no_sonar_and_the_chunks_of_a_registered_one_do() {
    let mut server = server();
    let first = server.login("first");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = pos_of(&mut server, first);
    server.with_net(|_, w| {
        w.set_block_with_metadata(px + 2, py, pz + 2, sonar::SONAR, 0, 3);
    });
    server.tick();
    // two players join; the second tells the server it knows the block before its first chunk
    let old = server.login("old");
    let new = server.login("new");
    register(&mut server, new);
    for _ in 0..6 {
        server.tick();
    }
    let (old_ids, new_ids) = (chunk_ids(&mut server, old), chunk_ids(&mut server, new));
    assert!(!old_ids.is_empty(), "the old client was sent chunks");
    assert!(!old_ids.contains(&(sonar::SONAR as u8)), "no Sonar id in the old client's chunks");
    assert!(old_ids.contains(&25), "the note block stands in");
    // (the registration may come after its first chunk: the Sonar is then sent as a block change)
    let changes: Vec<i32> = packets_of(&mut server, new, 0, 53).iter().map(|b| i32::from(u16::from_be_bytes([b[9], b[10]]))).collect();
    assert!(new_ids.contains(&(sonar::SONAR as u8)) || changes.contains(&sonar::SONAR), "the registered client is sent the Sonar");
}

#[test]
fn a_sonar_in_the_hands_is_a_note_block_to_a_client_without_the_channel() {
    let mut server = server();
    let old = server.login("old");
    for _ in 0..3 {
        server.tick();
    }
    let from = sent(&mut server, old);
    server.with_net(|net, w| {
        let eid = net.players[old].eid;
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            p.inventory.items[3] = Some(ItemStack::new(sonar::SONAR, 5, 0));
        }
    });
    // (the server sees the slot change at the end of its tick and sends the slot)
    for _ in 0..2 {
        server.tick();
    }
    let mut found = false;
    for body in packets_of(&mut server, old, from, 103) {
        let mut p = mc_net::packets_gen::InventoryMenuSlotContent::default();
        p.read(&mut In::new(&body)).expect("a slot");
        if let Some(it) = p.item {
            assert_ne!(it.id, sonar::SONAR, "no Sonar item reaches the old client");
            found |= it.id == 25 && it.size == 5;
        }
    }
    assert!(found, "a stack of 5 note blocks in its place");
}

#[test]
fn registering_late_sends_the_sonars_and_the_inventory_again_as_what_they_are() {
    let mut server = server();
    let idx = server.login("late");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = pos_of(&mut server, idx);
    let at = (px + 2, py, pz + 2);
    server.with_net(|net, w| {
        w.set_block_with_metadata(at.0, at.1, at.2, sonar::SONAR, 0, 3);
        let eid = net.players[idx].eid;
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            p.inventory.items[3] = Some(ItemStack::new(sonar::SONAR, 2, 0));
        }
    });
    for _ in 0..2 {
        server.tick();
    }
    let from = sent(&mut server, idx);
    register(&mut server, idx);
    let blocks: Vec<i32> = packets_of(&mut server, idx, from, 53).iter().map(|b| i32::from(u16::from_be_bytes([b[9], b[10]]))).collect();
    assert!(blocks.contains(&sonar::SONAR), "the Sonar is sent again: {blocks:?}");
    let mut stacks = Vec::new();
    for body in packets_of(&mut server, idx, from, 104) {
        let mut p = mc_net::packets::InventoryMenuContent::default();
        p.read(&mut In::new(&body)).expect("window items");
        stacks.extend(p.items.expect("items").into_iter().flatten().map(|i| i.id));
    }
    assert!(stacks.contains(&sonar::SONAR), "and the inventory");
}

#[test]
fn with_the_switch_off_a_leftover_sonar_is_still_a_note_block_to_an_old_client() {
    let mut server = server();
    let old = server.login("old");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = pos_of(&mut server, old);
    let from = sent(&mut server, old);
    sonar::scoped(false, || {
        server.with_net(|_, w| {
            w.set_block_with_metadata(px + 2, py, pz + 2, sonar::SONAR, 0, 3);
        });
        for _ in 0..3 {
            server.tick();
        }
    });
    let ids: Vec<i32> = packets_of(&mut server, old, from, 53).iter().map(|b| i32::from(u16::from_be_bytes([b[9], b[10]]))).collect();
    // (FALLBACKS F3: the client below the Sonar's level is sent the stand-in whatever the switch says: it can never meet the id)
    assert!(!ids.contains(&sonar::SONAR) && ids.contains(&25), "a note block in its place: {ids:?}");
}
