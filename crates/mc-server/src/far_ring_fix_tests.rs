//! The bookkeeping of the far ring (SRV-RD): its centre is the chunk map's, a queued unload never outlives the ring it was queued for, reader results
//! are routed by a server-wide ticket, a late read never replaces a newer copy, a respawn in the same dimension keeps what the client holds, and a
//! chunk the world has not populated yet is not sent. (A child module of `far_ring`: it looks at the private state.)

use super::*;
use crate::far_ring_tests::{cells, far_keys, got, new_world, save_world, sent_len, stage, tick, tick_until, Got, Stage, Temp, SEED, VIEW};
use std::time::Duration;

/// The chunks the client holds, replayed from what it was sent: far and real bulk packets add, unload packets remove.
fn client_holds(s: &mut Stage) -> HashSet<(i32, i32)> {
    let mut held = HashSet::new();
    for g in got(s, 0) {
        match g {
            Got::Bulk(keys) => held.extend(keys),
            Got::Unload(x, z) => {
                held.remove(&(x, z));
            }
            Got::Mark(..) => {}
        }
    }
    held
}

/// The server's idea of player `idx`'s ring, for a failed wait.
fn dump(s: &mut Stage, idx: usize) -> String {
    let net = s.server.net();
    let p = &net.players[idx];
    let st = &p.far.st;
    format!(
        "centre {:?} tracked ({}, {}) want {} sent {} absent {} inflight {} ready {} unload {} cells {} cursor {} ticket {} pending {} stats {:?} brake {}",
        st.center,
        p.tracked_x,
        p.tracked_z,
        net.far_wanted(idx),
        st.sent.len(),
        st.absent.len(),
        st.inflight.len(),
        st.ready.len(),
        st.unload.len(),
        st.offsets.len(),
        st.cursor,
        st.ticket,
        p.pending_chunks.len(),
        net.far_stats,
        net.far_brake.level()
    )
}

/// Ticks until the server thinks player `idx`'s client holds every key of `want`.
fn wait_whole(s: &mut Stage, idx: usize, want: &HashSet<(i32, i32)>) {
    let ok = tick_until(s, 60, |s| {
        let keys = s.server.net().far_sent_keys(idx);
        want.iter().all(|k| keys.binary_search(k).is_ok())
    });
    if !ok {
        let keys = s.server.net().far_sent_keys(idx);
        let missing: Vec<_> = want.iter().filter(|k| keys.binary_search(k).is_err()).take(8).collect();
        panic!("the ring is not whole: missing {} e.g. {missing:?}; {}", want.iter().filter(|k| keys.binary_search(k).is_err()).count(), dump(s, idx));
    }
}

fn teleport_chunks(s: &mut Stage, dx: i32) {
    let eid = s.server.net().players[s.idx].eid;
    s.server.with_net(|net, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x += f64::from(dx) * 16.0;
        }
        net.chunk_map_move_player(world, eid);
        // (a teleport loads the chunks round the landing: the world ticks a player only when the chunks within 32 blocks exist)
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get(&eid) {
            let (cx, cz) = ((p.base.x as i32) >> 4, (p.base.z as i32) >> 4);
            for dx in -3..=3 {
                for dz in -3..=3 {
                    world.load_chunk(cx + dx, cz + dz);
                }
            }
        }
    });
}

fn run(s: &mut Stage, ticks: usize) {
    for _ in 0..ticks {
        tick(s);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_ring_is_centred_on_the_chunk_maps_tracked_position_not_the_live_one() {
    let tmp = Temp::new("fixcentre");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let c = s.center;
    let eid = s.server.net().players[s.idx].eid;
    // the player stands one block inside its chunk, and the chunk map tracks it there
    let (tx, tz) = (f64::from(c.0) * 16.0 + 15.0, f64::from(c.1) * 16.0 + 8.0);
    s.server.with_net(|net, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x = tx;
            p.base.z = tz;
        }
        net.players[0].tracked_x = tx;
        net.players[0].tracked_z = tz;
    });
    let want = cells(c, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let (sent0, unloaded0, mark) = (s.server.net().far_stats.sent, s.server.net().far_stats.unloaded, sent_len(&mut s));
    // it drifts 2 blocks over the chunk line: the live chunk is the next one, the tracked one (the real view) stays
    s.server.with_net(|_, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x = tx + 2.0;
        }
    });
    run(&mut s, 60);
    assert_eq!(s.server.net().far_stats.sent, sent0, "no chunk is sent again");
    assert_eq!(s.server.net().far_stats.unloaded, unloaded0, "nothing is unloaded");
    assert!(!got(&mut s, mark).iter().any(|g| matches!(g, Got::Bulk(_) | Got::Unload(..))));
    let keys = s.server.net().far_sent_keys(s.idx);
    assert!(keys.iter().all(|&(x, z)| fr::distance(c, x, z) > VIEW), "no far key lies inside the real view of the tracked chunk");
    assert_eq!(keys.len(), want.len());
}

#[test]
fn a_teleport_away_and_back_leaves_no_hole_from_the_unloads_still_queued() {
    let tmp = Temp::new("fixtp");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    teleport_chunks(&mut s, 25);
    // one far tick (not a world tick: the world would unload the chunk the raw teleport left the player registered in, and stop ticking it):
    // 64 of the ~440 unloads go, the rest wait in the queue
    let idx = s.idx;
    s.server.with_net(|net, world| net.far_tick(world, idx, false));
    assert!(!s.server.net().players[s.idx].far.st.unload.is_empty(), "unloads are still queued");
    teleport_chunks(&mut s, -25);
    let mark = sent_len(&mut s);
    let idx = s.idx;
    wait_whole(&mut s, idx, &want);
    run(&mut s, 20);
    for g in got(&mut s, mark) {
        if let Got::Unload(x, z) = g {
            assert!(fr::distance(s.center, x, z) > 10, "({x}, {z}) is inside the ring and was unloaded");
        }
    }
    let held = client_holds(&mut s);
    for k in s.server.net().far_sent_keys(s.idx) {
        assert!(held.contains(&k), "the server says the client holds {k:?}, a stale unload took it");
    }
    assert!(want.iter().all(|k| held.contains(k)), "the client holds the whole ring");
}

#[test]
fn a_render_distance_down_and_up_again_leaves_no_hole() {
    let tmp = Temp::new("fixrd");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    s.server.net().players[s.idx].far.client_rd = 5;
    tick(&mut s);
    assert!(!s.server.net().players[s.idx].far.st.unload.is_empty());
    s.server.net().players[s.idx].far.client_rd = 10;
    let idx = s.idx;
    wait_whole(&mut s, idx, &want);
    run(&mut s, 20);
    assert!(s.server.net().players[s.idx].far.st.unload.is_empty(), "the queue is empty");
    let held = client_holds(&mut s);
    assert!(want.iter().all(|k| held.contains(k)), "the client holds the whole ring");
}

#[test]
fn reader_results_are_routed_by_ticket_and_a_dead_ticket_gets_nothing() {
    let pool = FarPool::new(2);
    let job = |ticket, cx| Job { ticket, dir: PathBuf::from("no/such/dir"), cx, cz: 0, has_sky: true, zstd: false, known: None, region: false };
    pool.submit(job(1, 11));
    pool.submit(job(2, 22));
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while lock(&pool.shared.done).done.len() < 2 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    let two = pool.take(2);
    assert_eq!(two.iter().map(|d| d.cx).collect::<Vec<_>>(), vec![22], "a ticket gets only its own results");
    assert!(pool.take(2).is_empty());
    // a result waits for its owner however long it takes (no age limit)
    let one = pool.take(1);
    assert_eq!(one.iter().map(|d| d.cx).collect::<Vec<_>>(), vec![11]);
    // a ticket that died (a reset, a disconnect) gets nothing, finished, running or queued
    for cx in 0..40 {
        pool.submit(job(3, cx));
    }
    pool.release(3);
    std::thread::sleep(Duration::from_millis(300));
    assert!(pool.take(3).is_empty());
    assert_eq!(pool.outstanding(), 0);
}

#[test]
fn two_players_get_their_own_ring_and_their_own_ticket() {
    let tmp = Temp::new("fixtwo");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 8, 8, true);
    let second = s.server.login("far2");
    s.server.net().players[second].far.registered = true;
    s.server.net().players[second].far.client_rd = 8;
    // (the spawn spreads players: each ring is centred on its own chunk)
    let centre = |s: &mut Stage, i: usize| {
        let p = &s.server.net().players[i];
        ((p.tracked_x as i32) >> 4, (p.tracked_z as i32) >> 4)
    };
    let (c0, c1) = (centre(&mut s, 0), centre(&mut s, second));
    wait_whole(&mut s, 0, &cells(c0, 8));
    wait_whole(&mut s, second, &cells(c1, 8));
    let (t0, t1) = (s.server.net().players[0].far.st.ticket, s.server.net().players[second].far.st.ticket);
    assert!(t0 != 0 && t1 != 0 && t0 != t1, "tickets {t0} {t1}");
    // a player's reset kills only its own ticket: the other keeps its ring
    s.server.net().far_reset(second);
    assert_eq!(s.server.net().players[0].far.st.ticket, t0);
    assert_eq!(s.server.net().players[second].far.st.ticket, 0);
}

/// A finished read of (cx, cz) as the save holds it, put into the pool as if a reader thread had just finished it.
fn inject(s: &mut Stage, key: (i32, i32), known: Option<i32>) -> i32 {
    let dir = net_dir(s).join("region");
    let net = s.server.net();
    let ticket = net.players[0].far.st.ticket;
    let pool = net.far_pool.clone().expect("the pool exists");
    let mut reader = FarReader::new(dir);
    let FarRead::Chunk { chunk, saved } = reader.read(key.0, key.1, true) else { panic!("{key:?} is saved") };
    let (packet, raw) = data::far_chunk_packet(&chunk, key.0, key.1, true, false);
    let mut r = lock(&pool.shared.done);
    r.live.insert(ticket);
    r.done.push(Done { ticket, cx: key.0, cz: key.1, known, outcome: Outcome::Chunk { packet: Box::new(packet), saved, raw, foreign: false } });
    saved
}

fn net_dir(s: &mut Stage) -> PathBuf {
    s.server.world.storage.as_ref().expect("a save").dir.clone()
}

#[test]
fn a_read_that_finishes_after_the_chunk_was_demoted_does_not_replace_the_live_copy() {
    let tmp = Temp::new("fixlate");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let (a, b) = ((s.center.0 + 5, s.center.1), (s.center.0, s.center.1 + 6));
    // `a`: the chunk entered the real view and left it again while a first read was out: the client holds the live copy (demoted)
    s.server.net().players[0].far.st.sent.insert(a, DEMOTED);
    inject(&mut s, a, None);
    // `b`: a look at the save time of the copy that was sent, out while the copy was replaced by another
    let saved_b = inject(&mut s, b, Some(12345));
    assert_ne!(saved_b, 12345);
    let (sent0, mark) = (s.server.net().far_stats.sent, sent_len(&mut s));
    run(&mut s, 10);
    assert_eq!(s.server.net().far_stats.sent, sent0, "neither late result is sent");
    assert_eq!(s.server.net().players[0].far.st.sent.get(&a), Some(&DEMOTED));
    assert!(far_keys(&got(&mut s, mark)).is_empty());
}

#[test]
fn a_respawn_in_the_same_dimension_keeps_what_the_client_holds_and_unloads_what_left_the_ring() {
    let tmp = Temp::new("fixrespawn");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let before = s.server.net().far_sent_keys(s.idx);
    let ticket = s.server.net().players[s.idx].far.st.ticket;
    // the respawn: the chunk map adds the player again (same dimension), and the client's ring is smaller now
    s.server.net().players[s.idx].far.client_rd = 6;
    s.server.net().far_reset(s.idx);
    assert_eq!(s.server.net().far_sent_keys(s.idx), before, "the server still knows what the client holds");
    assert_eq!(s.server.net().players[s.idx].far.st.ticket, 0, "a new ticket comes with the next read");
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_sent_keys(s.idx).len() == cells(s.center, 6).len()));
    run(&mut s, 20);
    assert!(s.server.net().players[s.idx].far.st.ticket > ticket);
    let held = client_holds(&mut s);
    assert!(held.iter().all(|&(x, z)| fr::distance(s.center, x, z) <= 6), "what lies outside the new ring was unloaded");
}

#[test]
fn a_chunk_the_world_has_not_populated_is_not_sent_and_is_looked_for_again_later() {
    let tmp = Temp::new("fixpop");
    // the world saves one chunk of the ring as the generator leaves the outermost chunks: not populated
    let key;
    {
        let mut world = new_world(&tmp.0);
        let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
        world.spawn_point = spawn;
        let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
        for dx in -12..=12 {
            for dz in -12..=12 {
                world.load_chunk(sx + dx, sz + dz);
            }
        }
        key = (sx + 6, sz);
        world.chunk_mut(key.0, key.1).expect("loaded").terrain_populated = false;
        world.save_all_chunks().expect("the world saves");
    }
    let mut s = stage(&tmp.0, 10, 10, true);
    let mut want = cells(s.center, 10);
    assert!(want.remove(&key));
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    run(&mut s, 30);
    assert_eq!(s.server.net().far_stats.sent as usize, want.len(), "everything but the unpopulated chunk");
    assert!(!s.server.net().far_sent_keys(s.idx).contains(&key));
    assert!(s.server.net().players[s.idx].far.st.absent.contains_key(&key), "it waits for a later look, like a missing chunk");
    assert!(s.server.net().far_stats.absent >= 1);
}
