//! C5 (`net_decode_thread`): the packets of the server are parsed on the decoder thread and the game applies the typed packets. The state the
//! client is in after every tick is the state the old path (parse on the main thread, read the bytes again at the apply) leaves it in; the buffers
//! the entity tick keeps between ticks carry nothing over; a keep-alive is answered and never reaches the queue; a packet that does not read ends the
//! connection where it stands.

use super::conn::{Connection, DecodeMode};
use super::*;
use mc_net::packets::RemoveEntities;
use mc_net::{Out, Packet};
use mc_server::integrated::MemoryPipe;

fn settings() -> Settings {
    Settings { language: "en_US".into(), view_distance: 3, chat_visibility: 0, chat_colors: true, difficulty: 2, show_cape: true, skin: None }
}

fn wire(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet writes");
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn client_world() -> World {
    let mut w = World::new(true);
    for cx in -3..6 {
        for cz in -3..6 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w.is_multiplayer = true;
    w
}

fn playing(mode: DecodeMode) -> (MemoryPipe, Remote) {
    let pipe = MemoryPipe::new();
    pipe.connect("Test");
    let mut remote = Remote::start(Connection::memory_with(pipe.clone(), mode), Phase::Play, "localhost", 0, "Test", settings());
    remote.phase = Phase::Play;
    (pipe, remote)
}

const MOBS: i32 = 40;

/// `AddMob` for a pig, as the wire has it (the packet type writes its synced data from an object the tests cannot make: the entries end with 127).
fn spawn(id: i32) -> Vec<u8> {
    let mut v = vec![24u8];
    v.extend(id.to_be_bytes());
    v.push(90);
    v.extend(((id % 8) * 32 * 2 + 16).to_be_bytes());
    v.extend((70 * 32i32).to_be_bytes());
    v.extend(((id / 8) * 32 * 2 + 16).to_be_bytes());
    v.extend([(id * 7) as u8, 0, (id * 7) as u8]);
    v.extend([0u8; 6]);
    v.push(127);
    v
}

/// What the server sends in tick `t` (a recording: the same bytes every run): the first tick spawns the mobs, then every mob moves, turns its head and
/// gets a velocity; some get their metadata, a mob goes away every ten ticks, a keep-alive and a block change come in between.
fn tick_stream(t: i32) -> Vec<u8> {
    let mut s = Vec::new();
    if t == 0 {
        for id in 1..=MOBS {
            s.extend(spawn(id));
        }
    }
    for id in 1..=MOBS {
        if t % 10 == 9 && id == t / 10 + 1 {
            s.extend(wire(&RemoveEntities { ids: Some(vec![id]) }));
            continue;
        }
        s.extend(wire(&EntityMovePositionAndAngles { id, dx: (t % 5 - 2) as i8, dy: 0, dz: (id % 3 - 1) as i8, yaw: (t * 3 + id) as i8, pitch: (t % 7) as i8, hasAngles: true }));
        s.extend(wire(&EntityHeadAngles { id, headYaw: (t * 5 + id) as i8 }));
        s.extend(wire(&EntityVelocity { id, velocityX: t * 11 - id, velocityY: id, velocityZ: -t }));
        if id % 4 == 0 {
            s.extend(wire(&EntityData { id, dataEntries: Some(vec![Some(mc_net::packets::SyncedEntry { type_: 0, id: 0, value: Some(mc_net::packets::SyncedValue::Byte((t % 2) as i8)), dirty: true })]) }));
        }
        if id == 20 {
            s.extend(wire(&KeepAlive { timeMillis: t }));
            s.extend(wire(&BlockUpdate { x: t, y: 70, z: 0, block: 1, metadata: 0 }));
        }
    }
    s
}

/// The state after a tick: the events that carry no randomness (a sound's pitch and a particle's spread come from the entities' clock-seeded
/// `Random`s), every entity's base, and the packet counts.
fn digest(remote: &Remote, world: &mut World, events: &[Event]) -> String {
    let mut s = String::new();
    for e in events {
        if !matches!(e, Event::Sound { .. } | Event::Particle { .. }) {
            s.push_str(&format!("{e:?}\n"));
        }
    }
    for (id, r) in &remote.entities.map {
        let b = r.entity.base();
        s.push_str(&format!("{id}: {:?} {:?} {:?} {:?} {:?} {:?} {:?} {}\n", (b.x, b.y, b.z), (b.prev_x, b.prev_y, b.prev_z), (b.yaw, b.pitch), (b.velocity_x, b.velocity_y, b.velocity_z), b.ticks, b.removed, r.data, b.id));
    }
    s.push_str(&format!("{:?} block={}\n", remote.packets_in, world.get_block(5, 70, 0)));
    s
}

/// Runs the recording through a client in `mode`, the bytes of a tick fed in pieces cut at `cuts` (so packets are split at odd places), and
/// returns the digest after every tick.
fn run(mode: DecodeMode, cuts: &[usize], ticks: i32) -> Vec<String> {
    let (pipe, mut remote) = playing(mode);
    let mut world = client_world();
    let mut out = Vec::new();
    let mut carry = Vec::new();
    for t in 0..ticks {
        carry.extend(tick_stream(t));
        // (feed everything up to the last whole packet of the stream: the pieces are cut anywhere, the tick sees what has come)
        for &c in cuts {
            let at = (carry.len() * c / 100).min(carry.len());
            pipe.feed_client(carry.drain(..at).collect());
        }
        pipe.feed_client(std::mem::take(&mut carry));
        let ev = remote.tick(&mut world);
        out.push(digest(&remote, &mut world, &ev));
    }
    out
}

#[test]
fn a_recorded_stream_gives_the_same_state_every_tick_on_the_decoder_thread_and_on_the_old_path() {
    let old = run(DecodeMode::Inline, &[], 45);
    for cuts in [&[][..], &[37][..], &[13, 50, 90][..]] {
        let new = run(DecodeMode::Thread, cuts, 45);
        assert_eq!(old.len(), new.len());
        for (t, (a, b)) in old.iter().zip(&new).enumerate() {
            assert_eq!(a, b, "tick {t}, cut at {cuts:?}");
        }
    }
    // the recording does move things (a test that compares two empty worlds proves nothing)
    assert!(old[0].contains("1: "), "{}", old[0]);
    assert_ne!(old[1], old[2]);
    assert!(!old[44].contains("\n1: "), "mob 1 was removed at tick 9");
}

#[test]
fn a_packet_made_from_bytes_reads_them_each_time_it_is_asked() {
    let p = EntityVelocity { id: 7, velocityX: 1, velocityY: -2, velocityZ: 3 };
    let raw = conn::Raw::new(wire(&p));
    assert_eq!(raw.id(), 28);
    let a: EntityVelocity = raw.parse();
    let b: EntityVelocity = raw.parse();
    assert_eq!((a.id, a.velocityX, a.velocityY, a.velocityZ), (7, 1, -2, 3));
    assert_eq!((b.id, b.velocityX, b.velocityY, b.velocityZ), (7, 1, -2, 3));
}

#[test]
fn a_keepalive_is_answered_on_either_path_and_never_reaches_the_queue() {
    for mode in [DecodeMode::Inline, DecodeMode::Thread] {
        let (pipe, mut remote) = playing(mode);
        let mut world = client_world();
        let mut stream = wire(&KeepAlive { timeMillis: 4711 });
        stream.extend(wire(&BlockUpdate { x: 1, y: 70, z: 1, block: 1, metadata: 0 }));
        stream.extend(wire(&KeepAlive { timeMillis: 4712 }));
        pipe.feed_client(stream);
        remote.tick(&mut world);
        assert_eq!(world.get_block(1, 70, 1), 1, "{mode:?}: the block change in between was applied");
        assert_eq!(remote.conn.sent, 10, "{mode:?}: both keep-alives were answered (5 bytes each)");
        assert!(!remote.packets_in.contains_key(&0), "{mode:?}: a keep-alive is not a packet of the queue");
    }
}

#[test]
fn a_packet_that_does_not_read_ends_the_connection_after_the_packets_before_it_on_either_path() {
    let mut seen = Vec::new();
    for mode in [DecodeMode::Inline, DecodeMode::Thread] {
        let (pipe, mut remote) = playing(mode);
        let mut world = client_world();
        // (id 99 is no packet)
        let mut stream = wire(&BlockUpdate { x: 2, y: 70, z: 2, block: 1, metadata: 0 });
        stream.extend([99u8, 1, 2, 3]);
        stream.extend(wire(&BlockUpdate { x: 3, y: 70, z: 3, block: 1, metadata: 0 }));
        pipe.feed_client(stream);
        let mut ev = Vec::new();
        for _ in 0..3 {
            ev.extend(remote.tick(&mut world));
        }
        assert_eq!(world.get_block(2, 70, 2), 1, "{mode:?}: the packet before the bad one was applied");
        assert_eq!(world.get_block(3, 70, 3), 0, "{mode:?}: the one after it was not");
        let ended: Vec<String> = ev.iter().filter(|e| matches!(e, Event::Disconnected(_))).map(|e| format!("{e:?}")).collect();
        assert_eq!(ended.len(), 1, "{mode:?}: {ev:?}");
        seen.push(ended);
    }
    assert_eq!(seen[0], seen[1], "the same reason");
    assert!(seen[0][0].contains("Bad packet id 99"), "{:?}", seen[0]);
}

#[test]
fn the_end_of_a_socket_comes_after_the_packets_it_sent_on_either_path() {
    for mode in [DecodeMode::Inline, DecodeMode::Thread] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = Connection::open_with("127.0.0.1", port, mode).ok().unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let mut remote = Remote::start(conn, Phase::Play, "127.0.0.1", port as i32, "Test", settings());
        let mut world = client_world();
        use std::io::Write;
        peer.write_all(&wire(&BlockUpdate { x: 4, y: 70, z: 4, block: 1, metadata: 0 })).unwrap();
        drop(peer);
        let mut ev = Vec::new();
        let until = Instant::now() + Duration::from_secs(5);
        while !ev.iter().any(|e| matches!(e, Event::Disconnected(_))) && Instant::now() < until {
            ev.extend(remote.tick(&mut world));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(world.get_block(4, 70, 4), 1, "{mode:?}");
        assert!(ev.iter().any(|e| matches!(e, Event::Disconnected(_))), "{mode:?}: {ev:?}");
    }
}

/// The key exchange's end: the packets after the server's empty `ClientReply` are encrypted, the ones in the same read before and around it are not.
#[test]
fn the_packets_after_the_encryption_switch_decrypt_on_either_path() {
    let secret = [7u8; 16];
    let blocks: Vec<BlockUpdate> = (0..5).map(|i| BlockUpdate { x: i, y: 70, z: i, block: 1 + i, metadata: 0 }).collect();
    for mode in [DecodeMode::Inline, DecodeMode::Thread] {
        for cut in [0usize, 9, 33, 70] {
            let pipe = MemoryPipe::new();
            let mut conn = Connection::memory_with(pipe.clone(), mode);
            conn.encrypt_from_now(&secret);
            let mut stream = wire(&blocks[0]);
            stream.extend(wire(&ClientReply::default()));
            let mut enc = wire(&blocks[1]);
            enc.extend(wire(&KeepAlive { timeMillis: 5 }));
            for b in &blocks[2..] {
                enc.extend(wire(b));
            }
            mc_net::cfb8::Cfb8::new(&secret).encrypt(&mut enc);
            stream.extend(enc);
            let cut = cut.min(stream.len());
            pipe.feed_client(stream[..cut].to_vec());
            let mut got = Vec::new();
            while let Some(raw) = conn.next_packet() {
                got.push(raw);
            }
            pipe.feed_client(stream[cut..].to_vec());
            while let Some(raw) = conn.next_packet() {
                got.push(raw);
            }
            let ids: Vec<u8> = got.iter().map(|r| r.id()).collect();
            assert_eq!(ids, vec![53u8, 252, 53, 53, 53, 53], "{mode:?} cut {cut}");
            let xs: Vec<(i32, i32)> = got.iter().filter(|r| r.id() == 53).map(|r| r.parse::<BlockUpdate>()).map(|b| (b.x, b.block)).collect();
            assert_eq!(xs, vec![(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)], "{mode:?} cut {cut}");
            assert_eq!(conn.sent, 5, "{mode:?} cut {cut}: the keep-alive inside the encrypted part was answered");
        }
    }
}

#[test]
fn the_entity_tick_buffers_carry_nothing_from_one_tick_to_the_next() {
    let (pipe, mut remote) = playing(DecodeMode::Thread);
    let mut world = client_world();
    let mut stream = Vec::new();
    for id in 1..=6 {
        stream.extend(spawn(id));
    }
    pipe.feed_client(stream);
    remote.tick(&mut world);
    assert_eq!(remote.entities.tick_ids_for_test(), vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(remote.entities.tick_box_ids_for_test(), vec![1, 2, 3, 4, 5, 6]);
    // two of them go away: the next tick's lists are the six minus two, not the six with stale ones
    pipe.feed_client(wire(&RemoveEntities { ids: Some(vec![2, 5]) }));
    remote.tick(&mut world);
    assert_eq!(remote.entities.tick_ids_for_test(), vec![1, 3, 4, 6]);
    assert_eq!(remote.entities.tick_box_ids_for_test(), vec![1, 3, 4, 6]);
    // all gone: empty lists
    pipe.feed_client(wire(&RemoveEntities { ids: Some(vec![1, 3, 4, 6]) }));
    remote.tick(&mut world);
    remote.tick(&mut world);
    assert!(remote.entities.tick_ids_for_test().is_empty());
    assert!(remote.entities.tick_box_ids_for_test().is_empty());
}

#[test]
fn a_failed_connection_drops_what_the_decoder_still_holds() {
    let (pipe, mut remote) = playing(DecodeMode::Thread);
    let mut world = client_world();
    pipe.feed_client(wire(&BlockUpdate { x: 6, y: 70, z: 6, block: 1, metadata: 0 }));
    remote.conn.answer_keepalives();
    remote.conn.fail("test".into());
    pipe.feed_client(wire(&BlockUpdate { x: 7, y: 70, z: 7, block: 1, metadata: 0 }));
    let ev = remote.tick(&mut world);
    assert_eq!(world.get_block(6, 70, 6), 0);
    assert_eq!(world.get_block(7, 70, 7), 0);
    assert!(ev.iter().any(|e| matches!(e, Event::Disconnected(_))), "{ev:?}");
}

/// Micro-bench of a tick on a busy server (`cargo test --release -- --ignored net_tick_bench --nocapture`): 200 mobs, a move, a head turn, a
/// velocity and (a quarter of them) a metadata packet each per tick, 400 ticks per round, old path against the decoder thread, interleaved.
#[test]
#[ignore]
fn net_tick_bench() {
    const N: i32 = 200;
    let stream_of = |t: i32| -> Vec<u8> {
        let mut s = Vec::new();
        if t == 0 {
            for id in 1..=N {
                s.extend(spawn(id));
            }
        }
        for id in 1..=N {
            s.extend(wire(&EntityMovePositionAndAngles { id, dx: (t % 5 - 2) as i8, dy: 0, dz: (id % 3 - 1) as i8, yaw: (t * 3 + id) as i8, pitch: 0, hasAngles: true }));
            s.extend(wire(&EntityHeadAngles { id, headYaw: (t * 5 + id) as i8 }));
            s.extend(wire(&EntityVelocity { id, velocityX: t * 11 - id, velocityY: id, velocityZ: -t }));
            if id % 4 == 0 {
                s.extend(wire(&EntityData { id, dataEntries: Some(vec![Some(mc_net::packets::SyncedEntry { type_: 0, id: 0, value: Some(mc_net::packets::SyncedValue::Byte((t % 2) as i8)), dirty: true })]) }));
            }
        }
        s
    };
    let streams: Vec<Vec<u8>> = (0..400).map(stream_of).collect();
    let bench = |mode: DecodeMode| -> (f64, f64) {
        let (pipe, mut remote) = playing(mode);
        let mut world = client_world();
        let (mut tick, mut main_total) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for (t, s) in streams.iter().enumerate() {
            // (the frame loop reads the socket between ticks: the decoder works while the main thread does other things)
            pipe.feed_client(s.clone());
            if mode == DecodeMode::Thread {
                remote.conn.answer_keepalives();
            }
            // (the rest of the frame: the core stays busy, as it is in a game; a sleep would let it cool and slow the tick after it)
            let until = std::time::Instant::now() + std::time::Duration::from_micros(300);
            while std::time::Instant::now() < until {
                std::hint::spin_loop();
            }
            let t0 = std::time::Instant::now();
            remote.fetch(&world);
            let fetched = t0.elapsed();
            remote.tick(&mut world);
            let d = t0.elapsed();
            if t >= 20 {
                tick += d;
                main_total += fetched;
            }
        }
        (tick.as_secs_f64() * 1000.0 / 380.0, main_total.as_secs_f64() * 1000.0 / 380.0)
    };
    for round in 0..3 {
        let a = bench(DecodeMode::Inline);
        let b = bench(DecodeMode::Thread);
        println!("round {round}: old path {:.3} ms a tick (read+parse {:.3}), decoder thread {:.3} ms a tick (wait for the decoder {:.3})", a.0, a.1, b.0, b.1);
    }
    // what the parse of a tick's packets costs (the decoder's work: it leaves the main thread with the decoder thread)
    let (pipe, mut remote) = playing(DecodeMode::Inline);
    let mut parse = std::time::Duration::ZERO;
    for s in streams.iter().skip(1).take(300) {
        pipe.feed_client(s.clone());
        let t0 = std::time::Instant::now();
        while remote.conn.next_packet().is_some() {}
        parse += t0.elapsed();
    }
    println!("parse of one tick's packets: {:.3} ms (once; the old path parsed them twice on the main thread)", parse.as_secs_f64() * 1000.0 / 300.0);
    // the old frame loop walked (and parsed) every unread packet in the socket's bytes at every frame (`take_keepalives`) until the tick took them
    let mut walk = std::time::Duration::ZERO;
    for s in streams.iter().skip(1).take(300) {
        let mut buf = s.clone();
        let t0 = std::time::Instant::now();
        let _ = mc_net::take_keepalives(&mut buf);
        walk += t0.elapsed();
    }
    println!("old per-frame keep-alive walk over a full tick of packets: {:.3} ms (a frame sees a part of a tick's bytes, all of it just before the tick)", walk.as_secs_f64() * 1000.0 / 300.0);
    // what a tick costs without the packets (the entity tick alone), for the split
    let (_pipe, mut remote) = playing(DecodeMode::Thread);
    let mut world = client_world();
    _pipe.feed_client((0..N).flat_map(spawn).collect());
    remote.tick(&mut world);
    let t0 = std::time::Instant::now();
    for _ in 0..380 {
        remote.tick(&mut world);
    }
    println!("entity tick alone (no packets): {:.3} ms a tick", t0.elapsed().as_secs_f64() * 1000.0 / 380.0);
}
