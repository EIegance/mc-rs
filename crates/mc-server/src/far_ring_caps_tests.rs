//! The upload caps of the far ring (SRV-RD slice C): a byte budget per connection, no far data in front of real chunks on a slow link (socket backlog,
//! unacked batches), and one server-wide budget shared by the players. (A child module of `far_ring`: it looks at the private state.)

use super::*;
use crate::far_ring_tests::{cells, save_world, stage, tick, tick_until, Stage, Temp, VIEW};
use mc_net::chunk_pace as cp;
use std::time::Duration;

/// A far chunk ready to send whose packet is `data` bytes (the wire size is that plus the framing).
fn ready(i: i32, data: usize) -> Ready {
    let packet = WorldChunks { compressedData: Some(vec![0; data]), ..Default::default() };
    Ready { key: (i, 0), packet: Box::new(packet), saved: 0, raw: data, foreign: false }
}

fn ready_state(n: usize, data: usize, credit: i64) -> FarState {
    FarState { ready: (0..n as i32).map(|i| ready(i, data)).collect(), credit, ..Default::default() }
}

fn net_of(s: &mut Stage) -> &mut crate::Net {
    s.server.net()
}

fn one_player(tag: &str) -> (Temp, Stage) {
    let tmp = Temp::new(tag);
    save_world(&tmp.0, 4);
    let s = stage(&tmp.0, 4, 6, true);
    (tmp, s)
}

#[test]
fn a_far_chunk_waits_while_the_socket_holds_too_much() {
    let (_t, mut s) = one_player("capback");
    let idx = s.idx;
    let net = net_of(&mut s);
    let st = ready_state(24, 10_000, i64::MAX);
    net.players[idx].write_backlog = BACKLOG_MAX;
    assert_eq!(net.far_affordable(idx, &st, 24), 0, "the socket already holds the most");
    net.players[idx].write_backlog = 0;
    // 10 KB chunks: the fifth takes the queue past 48 KB, so it is the last one
    assert_eq!(net.far_affordable(idx, &st, 24), 5);
    net.players[idx].write_backlog = BACKLOG_MAX - 1;
    assert_eq!(net.far_affordable(idx, &st, 24), 1, "room for one more: it may go over");
    // the rate budget still applies on top
    net.players[idx].write_backlog = 0;
    assert_eq!(net.far_affordable(idx, &st, 2), 2);
}

#[test]
fn the_connections_byte_budget_limits_the_fixed_rate_too() {
    let (_t, mut s) = one_player("capconn");
    let idx = s.idx;
    let net = net_of(&mut s);
    assert!(!net.pace_active(idx), "the fixed-rate path");
    net.players[idx].write_backlog = 0;
    // 25 KB left in the bucket, 10 KB chunks: three go (the third takes it below 0, paid back later)
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, 25_000), 24), 3);
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, 0), 24), 0);
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, -5_000), 24), 0, "in debt");
    assert_eq!(net.far_affordable(idx, &ready_state(0, 10_000, 25_000), 24), 0, "nothing ready");
    // a bucket of the full burst lets 24 chunks of 2 KB through in one tick (the usual ring fill is not slowed)
    assert_eq!(net.far_affordable(idx, &ready_state(24, 2_000, CONN_BURST), 24), 24);
}

#[test]
fn a_memory_connection_has_no_caps() {
    let (_t, mut s) = one_player("capmem");
    let idx = s.idx;
    let net = net_of(&mut s);
    net.players[idx].memory = true;
    net.players[idx].write_backlog = 100 * BACKLOG_MAX;
    net.far_share = 0;
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, 0), 24), 24);
}

#[test]
fn with_the_pacer_at_most_two_batches_wait_for_their_ack() {
    let (_t, mut s) = one_player("cappace");
    let idx = s.idx;
    let net = net_of(&mut s);
    net.chunk_send_auto = true;
    net.players[idx].pace.registered = true;
    assert!(net.pace_active(idx));
    let st = ready_state(24, 1_000, i64::MAX);
    assert_eq!(net.far_affordable(idx, &st, 24), 24);
    net.players[idx].pace.pacer.sent(1, 24, 24_000);
    assert_eq!(net.far_affordable(idx, &st, 24), 24, "one batch out");
    net.players[idx].pace.pacer.sent(2, 24, 24_000);
    assert_eq!(net.players[idx].pace.pacer.unacked(), FAR_MAX_UNACKED);
    assert_eq!(net.far_affordable(idx, &st, 24), 0, "two batches wait: far data does not queue behind them");
    // the client acks the first: far data flows again
    let seq = 1;
    net.players[idx].pace.pacer.ack(3, &cp::Ack { seq, backlog: 0, throughput: 2000 });
    assert_eq!(net.players[idx].pace.pacer.unacked(), 1);
    assert_eq!(net.far_affordable(idx, &st, 24), 24);
}

#[test]
fn the_server_wide_share_limits_what_one_player_may_send() {
    let (_t, mut s) = one_player("capshare");
    let idx = s.idx;
    let net = net_of(&mut s);
    net.players[idx].write_backlog = 0;
    net.far_share = 15_000;
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, i64::MAX), 24), 2);
    net.far_share = 0;
    assert_eq!(net.far_affordable(idx, &ready_state(24, 10_000, i64::MAX), 24), 0);
    net.far_share = i64::MAX;
    assert!(net.far_affordable(idx, &ready_state(24, 10_000, i64::MAX), 24) > 0);
}

/// The biggest far or real chunk packet in the player's log.
fn biggest_chunk_packet(s: &mut Stage, idx: usize) -> usize {
    s.server.net().players[idx].sent.iter().filter(|p| p.id == 56).map(|p| p.bytes.as_deref().map_or(0, <[u8]>::len)).max().unwrap_or(0)
}

#[test]
fn on_a_dead_slow_link_the_far_queue_stops_at_the_backlog_limit() {
    let tmp = Temp::new("capslow");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 12, 12, true);
    let total = cells(s.center, 12).len() as u64;
    let idx = s.idx;
    assert!(tick_until(&mut s, 60, |s| s.server.net().players[s.idx].pending_chunks.is_empty()));
    // the socket drains 300 bytes a tick (a 0.05 Mbit/s link): the transport's view of what is queued is fed back every tick
    let mut queue = 0usize;
    let base = s.server.net().far_stats.bytes;
    let mut peak = 0usize;
    for _ in 0..150 {
        let before = s.server.net().far_stats.bytes;
        s.server.net().players[idx].write_backlog = queue;
        tick(&mut s);
        queue += (s.server.net().far_stats.bytes - before) as usize;
        queue = queue.saturating_sub(300);
        peak = peak.max(queue);
        std::thread::sleep(Duration::from_millis(1));
    }
    let maxw = biggest_chunk_packet(&mut s, idx) + PACKET_OVERHEAD;
    let st = s.server.net().far_stats;
    assert!(peak <= BACKLOG_MAX + maxw, "queue peak {peak} over the limit {BACKLOG_MAX} + a chunk {maxw}");
    let sent = st.bytes - base;
    // the link took 150 * 300 bytes; the rest of what was sent is the queue, which is bounded
    assert!(sent as usize <= 150 * 300 + BACKLOG_MAX + maxw, "{sent} bytes sent on a link that took {}", 150 * 300);
    // (a flat test chunk is tiny, so the ring may be whole before the queue fills; the unit tests above fill it with 10 KB chunks)
    assert!(st.sent > 0 && st.sent <= total, "{} of {total} chunks", st.sent);
}

#[test]
fn real_chunks_never_wait_behind_a_far_queue_and_go_before_more_far_chunks() {
    let tmp = Temp::new("capreal");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 12, 12, true);
    let idx = s.idx;
    assert!(tick_until(&mut s, 60, |s| s.server.net().players[s.idx].pending_chunks.is_empty()));
    let mut queue = 0usize;
    for _ in 0..80 {
        let before = s.server.net().far_stats.bytes;
        s.server.net().players[idx].write_backlog = queue;
        tick(&mut s);
        queue += (s.server.net().far_stats.bytes - before) as usize;
        queue = queue.saturating_sub(500);
    }
    // the player walks on: real chunks are pending now
    let eid = s.server.net().players[idx].eid;
    s.server.with_net(|net, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x += 5.0 * 16.0;
        }
        net.chunk_map_move_player(world, eid);
    });
    let maxw = biggest_chunk_packet(&mut s, idx) + PACKET_OVERHEAD;
    assert!(queue <= BACKLOG_MAX + maxw, "{queue} bytes of far data are queued in front of the real chunks");
    assert!(!s.server.net().players[idx].pending_chunks.is_empty(), "the walk made real chunks pending");
    // until the last real chunk is out, not one far chunk goes
    let far_before = s.server.net().far_stats.sent;
    for _ in 0..40 {
        s.server.net().players[idx].write_backlog = queue;
        let pending_at_start = !s.server.net().players[idx].pending_chunks.is_empty();
        let far0 = s.server.net().far_stats.sent;
        if !pending_at_start {
            break;
        }
        tick(&mut s);
        assert_eq!(s.server.net().far_stats.sent, far0, "a far chunk went out on a tick that had real chunks to send");
    }
    assert!(s.server.net().players[idx].pending_chunks.is_empty(), "the real chunks went out");
    assert_eq!(s.server.net().far_stats.sent, far_before);
}

#[test]
fn the_server_wide_limit_is_shared_between_the_players() {
    let tmp = Temp::new("capglobal");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 12, 12, true);
    for k in 1..3 {
        let i = s.server.login(&format!("far{k}"));
        s.server.net().players[i].far.registered = true;
        s.server.net().players[i].far.client_rd = 12;
    }
    assert_eq!(s.server.net().players.len(), 3);
    // the readers get ready chunks queued up while nothing may be sent
    let n = s.server.net().players.len();
    let mut blocked = |s: &mut Stage, on: bool| {
        for i in 0..n {
            s.server.net().players[i].write_backlog = if on { BACKLOG_MAX } else { 0 };
        }
    };
    for _ in 0..400 {
        blocked(&mut s, true);
        tick(&mut s);
        std::thread::sleep(Duration::from_millis(2));
        let ok = (0..n).all(|i| s.server.net().players[i].far.st.ready.len() >= 12);
        if ok {
            break;
        }
    }
    // two chunks a tick for all three players together (a chunk of the flat test world is small: the limit is measured in chunks)
    let avg = (0..n).flat_map(|i| s.server.net().players[i].far.st.ready.iter().map(wire_size).collect::<Vec<_>>()).sum::<usize>() / (n * 12);
    let limit = 2 * avg;
    s.server.net().far_upload_bytes_per_tick = limit;
    let base = s.server.net().far_stats.bytes;
    let sent0: Vec<usize> = (0..n).map(|i| s.server.net().players[i].far.st.sent.len()).collect();
    const TICKS: usize = 60;
    for _ in 0..TICKS {
        blocked(&mut s, false);
        tick(&mut s);
        std::thread::sleep(Duration::from_millis(1));
    }
    let maxw = (0..n).map(|i| biggest_chunk_packet(&mut s, i)).max().unwrap() + PACKET_OVERHEAD;
    let bytes = (s.server.net().far_stats.bytes - base) as usize;
    // (the bucket holds four ticks of the limit from the warm-up)
    assert!(bytes <= limit * (TICKS + 4) + n * maxw, "{bytes} bytes sent over the limit of {limit} a tick for {TICKS} ticks (+ 4 ticks banked, + {n} chunks of {maxw})");
    let gained: Vec<usize> = (0..n).map(|i| s.server.net().players[i].far.st.sent.len() - sent0[i]).collect();
    let all: usize = gained.iter().sum();
    let unlimited_demand = TICKS * n * 12;
    // (a flat test chunk is small: when the limit does not bind, every player still got chunks)
    assert!(all > 0, "no far chunk was sent");
    if bytes + n * maxw >= limit * TICKS {
        // it bound: nobody was starved
        assert!(gained.iter().all(|&g| g * 8 >= all), "unfair shares {gained:?}");
    }
    assert!(all < unlimited_demand, "the limit changed nothing: {gained:?}");
}

#[test]
fn off_means_no_caps_and_no_state_touched() {
    let tmp = Temp::new("capoff");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 0, 6, true);
    for _ in 0..10 {
        tick(&mut s);
    }
    let net = s.server.net();
    assert_eq!(net.far_stats.bytes, 0);
    assert_eq!(net.far_credit_tick, i32::MIN, "the far ring was never entered");
    let _ = VIEW;
}
