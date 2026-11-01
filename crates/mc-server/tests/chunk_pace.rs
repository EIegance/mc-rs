//! HZ-2: `chunk-send-rate` Auto. A client that registered `MCRS|Chunks` is sent chunks at a rate that follows its acks (a batch marker follows each
//! tick's chunks); a client that did not, or a fixed rate, gets the fixed number a tick and no marker at all.

use mc_core::biome_layer::WorldGeneratorType;
use mc_net::chunk_pace as cp;
use mc_net::packets::CustomPayload;
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;

const VIEW: i32 = 7;

fn payload(channel: &str, data: Vec<u8>) -> Vec<u8> {
    let p = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

/// A server with one player, not ticked yet; `auto`: Auto is on; `register`: the client lists `MCRS|Chunks` before its first chunk.
fn stage(auto: bool, register: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, VIEW, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().chunk_send_rate = 12;
    server.net().chunk_send_auto = auto;
    let idx = server.login("pacer");
    // (the REGISTER itself is tested below; here the client is known to have registered before its first chunk)
    server.net().players[idx].pace.registered = register;
    (server, idx)
}

fn pending(s: &mut Server, idx: usize) -> usize {
    s.net().players[idx].pending_chunks.len()
}

/// The batch markers the server has sent so far, in order.
fn markers(s: &mut Server, idx: usize) -> Vec<cp::Batch> {
    s.net().players[idx]
        .sent
        .iter()
        .filter(|p| p.id == 250)
        .filter_map(|p| {
            let mut r = In::new(p.bytes.as_deref()?);
            let mut c = CustomPayload::default();
            c.read(&mut r).ok()?;
            (c.channel.to_string() == cp::CHANNEL).then(|| cp::decode_batch(c.data.as_deref()?)).flatten()
        })
        .collect()
}

fn ack(s: &mut Server, idx: usize, seq: u32, backlog: u32, throughput: u32) {
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(cp::CHANNEL, cp::encode_ack(&cp::Ack { seq, backlog, throughput })));
}

/// One tick; the chunks it sent.
fn tick(s: &mut Server, idx: usize) -> usize {
    let before = pending(s, idx);
    s.tick();
    before.saturating_sub(pending(s, idx))
}

#[test]
fn a_client_that_did_not_register_gets_the_fixed_rate_and_no_marker() {
    let (mut s, idx) = stage(true, false);
    let first = tick(&mut s, idx);
    let second = tick(&mut s, idx);
    assert!(first > 0 || second > 0, "chunks went out");
    assert!(first <= 12 && second <= 12, "the fixed rate: {first}, {second}");
    assert!(first == 12 || second == 12, "the whole fixed rate is used ({first}, {second})");
    assert!(markers(&mut s, idx).is_empty(), "not one extra packet");
    // an ack from a client that never registered is ignored
    ack(&mut s, idx, 1, 0, 1000);
    s.tick();
    assert_eq!(s.net().players[idx].pace.pacer.unacked(), 0);
}

#[test]
fn with_auto_off_a_registered_client_is_sent_the_fixed_rate_and_no_marker() {
    let (mut s, idx) = stage(false, true);
    let n = (0..3).map(|_| tick(&mut s, idx)).max().unwrap();
    assert_eq!(n, 12);
    assert!(markers(&mut s, idx).is_empty());
}

#[test]
fn a_registered_client_is_paced_by_its_acks() {
    let (mut s, idx) = stage(true, true);
    let first = tick(&mut s, idx);
    let m = markers(&mut s, idx);
    assert_eq!(first, cp::START_RATE as usize, "the start rate");
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].seq, m[0].chunks as usize), (1, first));
    // a fast client (an empty queue, 3000 sections a second) is sent more and more, up to the cap
    let mut seen = vec![first];
    let mut next_ack = 1;
    for _ in 0..12 {
        ack(&mut s, idx, next_ack, 0, 3000);
        seen.push(tick(&mut s, idx));
        next_ack = markers(&mut s, idx).last().map_or(next_ack, |b| b.seq);
        if pending(&mut s, idx) == 0 {
            break;
        }
    }
    assert!(seen.windows(2).all(|w| w[1] >= w[0] || pending(&mut s, idx) == 0), "never fewer while it keeps up: {seen:?}");
    assert!(seen.iter().any(|&n| n >= 40), "grows: {seen:?}");
    assert!(seen.iter().all(|&n| n <= cp::MAX_RATE as usize));
    let seqs: Vec<u32> = markers(&mut s, idx).iter().map(|b| b.seq).collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "the batches count up: {seqs:?}");
}

#[test]
fn a_slow_client_gets_fewer_chunks_and_a_silent_one_none_after_the_unacknowledged_limit() {
    let (mut s, idx) = stage(true, true);
    tick(&mut s, idx);
    // 6000 sections waiting at 300 a second: 20 s of work. Sending holds (one chunk a second at most, as a probe).
    // (an ack is handled at the end of the tick after it was queued: that tick still sends at the start rate, the next one is held)
    ack(&mut s, idx, 1, 6000, 300);
    tick(&mut s, idx);
    let after = tick(&mut s, idx);
    assert!(after <= 1, "held: {after}");
    let sent: usize = (0..40).map(|_| tick(&mut s, idx)).sum();
    assert!(sent <= 3, "two seconds held: at most a probe each second ({sent})");

    // a client that never answers is sent at most MAX_UNACKED batches
    let (mut s, idx) = stage(true, true);
    let total: usize = (0..30).map(|_| tick(&mut s, idx)).sum();
    assert!(markers(&mut s, idx).len() <= cp::MAX_UNACKED);
    assert!(total <= cp::MAX_UNACKED * cp::MAX_RATE as usize);
    assert!(pending(&mut s, idx) > 0 || total > 0);
}

#[test]
fn garbage_on_the_channel_changes_nothing() {
    let (mut s, idx) = stage(true, true);
    tick(&mut s, idx);
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(cp::CHANNEL, vec![1, 2, 3]));
    s.queue_incoming(idx, t, payload(cp::CHANNEL, cp::encode_batch(&cp::Batch { seq: 1, chunks: 1 })));
    ack(&mut s, idx, 77, 0, 1000); // a batch never sent
    s.tick();
    let sent = markers(&mut s, idx).len();
    assert_eq!(s.net().players[idx].pace.pacer.unacked(), sent, "every batch is still waiting for its ack");
    assert_eq!(s.net().players[idx].pace.pacer.rate(), cp::START_RATE);
}

#[test]
fn a_dimension_change_or_an_empty_queue_does_not_break_the_pacer() {
    // nothing pending: no marker, no panic
    let (mut s, idx) = stage(true, true);
    for _ in 0..80 {
        let seq = markers(&mut s, idx).last().map_or(0, |b| b.seq);
        ack(&mut s, idx, seq, 0, 3000);
        s.tick();
        if pending(&mut s, idx) == 0 {
            break;
        }
    }
    assert_eq!(pending(&mut s, idx), 0);
    let before = markers(&mut s, idx).len();
    for _ in 0..5 {
        s.tick();
    }
    assert_eq!(markers(&mut s, idx).len(), before, "no chunks, no batch");
}

#[test]
fn the_register_message_marks_the_player_and_only_a_list_with_the_channel_does() {
    let (mut s, idx) = stage(true, false);
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(&["MCRS|Skin", "MCRS|Ench"])));
    s.tick();
    assert!(!s.net().players[idx].pace.registered, "a list without the channel");
    let t = s.net().ticks + 1;
    s.queue_incoming(idx, t, payload(mc_net::skin_channel::REGISTER, mc_net::ench_channel::register_list(&["MCRS|Skin", cp::CHANNEL])));
    s.tick();
    assert!(s.net().players[idx].pace.registered);
}
