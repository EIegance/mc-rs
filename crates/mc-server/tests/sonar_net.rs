//! SPAWN-SONAR SN-2 through the server: a ping asked for by a Sonar block is scanned over several ticks (never more than the budget a tick, never loading a chunk) and
//! sent on `MCRS|Sonar` to the players near the block; no cooldown; the switch off is inert; a recipient that leaves mid-scan does no harm.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::block_entity::BlockEntity;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_core::sonar;
use mc_net::packets::CustomPayload;
use mc_net::sonar_channel::{self as ch, Msg};
use mc_net::{In, Packet};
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
        // never more columns than the budget a tick
        let progress = server.net().sonar.jobs.first().map(|j| j.progress());
        if let Some((done, total)) = progress {
            assert!(done <= ticks * mc_server::sonar::CHUNKS_PER_TICK, "{done} columns after {ticks} ticks");
            assert!(total > 100);
        }
        if messages(&mut server, idx, from).iter().any(|m| matches!(m, Msg::End { .. })) || ticks > 200 {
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
    assert!(ticks >= columns().div_ceil(8) - 1, "the job takes about columns / budget ticks, took {ticks}");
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
    for _ in 0..80 {
        server.tick();
    }
    ping(&mut server, at);
    for _ in 0..80 {
        server.tick();
    }
    let msgs = messages(&mut server, idx, from);
    let ids: Vec<u16> = msgs.iter().filter_map(|m| if let Msg::Begin { id, .. } = m { Some(*id) } else { None }).collect();
    assert_eq!(ids.len(), 2, "the first and the third request scan; the second was dropped while the first ran: {ids:?}");
    assert_ne!(ids[0], ids[1]);
    assert_eq!(msgs.iter().filter(|m| matches!(m, Msg::End { .. })).count(), 2);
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
    // nobody near: no job at all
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
    let from = sent(&mut server, other);
    ping(&mut server, at);
    server.tick();
    assert_eq!(server.net().sonar.jobs.len(), 1, "a scan runs");
    let conn = server.net().players[idx].conn;
    server.disconnect_conn(conn, "bye");
    let other = server.net().players.iter().position(|p| p.name == "stays").expect("the other player is still there");
    for _ in 0..60 {
        server.tick();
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
