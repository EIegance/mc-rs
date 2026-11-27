//! The decoder thread of the chunk packets (`chunk_decode`): the state it leaves the world in is the state `apply_chunks` leaves it in, the order of
//! the packets is kept (a block change after a chunk lands after it, an unload after a load), the frame's time and the backlog hold chunks back
//! without losing any, and a packet that does not read ends the connection where it stands.

use super::chunk_decode::{decode, Decoded, Env};
use super::chunks::{apply_chunks, insert_column, ChunkEvent};
use super::*;
use mc_core::chunk::Chunk;
use mc_core::worldgen_ext::WorldBounds;
use mc_net::packets::WorldChunks;
use mc_net::{Out, Packet};
use mc_server::integrated::MemoryPipe;

fn settings() -> Settings {
    Settings { language: "en_US".into(), view_distance: 3, chat_visibility: 0, chat_colors: true, difficulty: 2, show_cape: true, skin: None }
}

/// A server world with chunks (0..2, 0..2): stone with a different height in every column and some ore, sand and water on top.
fn source(has_sky: bool) -> World {
    let mut s = World::new(has_sky);
    for cz in 0..2 {
        for cx in 0..2 {
            let mut blocks = vec![0u8; 16 * 16 * 128];
            for bx in 0..16usize {
                for bz in 0..16usize {
                    let top = 40 + ((bx * 7 + bz * 3 + (cx * 5 + cz * 11) as usize) % 30);
                    for y in 0..top {
                        blocks[bx << 11 | bz << 7 | y] = if y + 1 == top { 12 } else if y % 9 == 4 { 14 } else { 1 };
                    }
                    if top < 50 {
                        for y in top..50 {
                            blocks[bx << 11 | bz << 7 | y] = 9;
                        }
                    }
                }
            }
            s.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, has_sky));
        }
    }
    s
}

/// What a client world looks like when nothing was received.
fn client(has_sky: bool, dimension: i32) -> World {
    let mut w = World::new(has_sky);
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.dimension = dimension;
    w
}

/// The wire form of a packet: the id, then the body.
fn wire(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet writes");
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn bulk(src: &World, cols: &[(i32, i32)]) -> WorldChunks {
    mc_server::data::chunks_packet(src, cols)
}

/// Everything of a chunk the game reads or counts, by name.
fn digest(c: &Chunk) -> Vec<(String, Vec<u8>)> {
    let mut d = Vec::new();
    for (i, s) in c.sections.iter().enumerate() {
        match s {
            None => d.push((format!("section {i}"), vec![0])),
            Some(s) => {
                d.push((format!("section {i} blocks"), s.blocks.to_vec()));
                d.push((format!("section {i} data"), s.data.to_vec()));
                d.push((format!("section {i} block light"), s.block_light.to_vec()));
                d.push((format!("section {i} sky light"), s.sky_light.as_ref().map_or(vec![7], |n| n.to_vec())));
                d.push((format!("section {i} add"), s.add.clone().unwrap_or(vec![9])));
            }
        }
    }
    d.push(("biomes".into(), c.biomes.to_vec()));
    d.push(("height map".into(), c.height_map.iter().flat_map(|h| h.to_le_bytes()).collect()));
    d.push(("precipitation".into(), c.precipitation_height.iter().flat_map(|h| h.to_le_bytes()).collect()));
    d.push(("lowest".into(), c.lowest_height.to_le_bytes().to_vec()));
    d.push(("border light".into(), c.next_border_light_check.to_le_bytes().to_vec()));
    d.push(("ext".into(), vec![c.ext.is_some() as u8]));
    d.push(("bounds".into(), [c.bounds().min_y.to_le_bytes(), c.bounds().max_y.to_le_bytes()].concat()));
    d
}

fn same_world(a: &World, b: &World, cols: &[(i32, i32)]) {
    assert_eq!(a.chunk_map().len(), b.chunk_map().len(), "the same chunks");
    for &(x, z) in cols {
        let (ca, cb) = (a.chunk(x, z).expect("a has it"), b.chunk(x, z).expect("b has it"));
        for ((name, da), (_, db)) in digest(ca).into_iter().zip(digest(cb)) {
            assert!(da == db, "chunk ({x}, {z}): {name} differs: {:?} vs {:?}", &da[..da.len().min(16)], &db[..db.len().min(16)]);
        }
    }
    assert_eq!(a.light_dirty, b.light_dirty, "the same sections are marked for the light");
}

const COLS: [(i32, i32); 4] = [(0, 0), (1, 0), (0, 1), (1, 1)];

/// A bulk packet put in the world the old way, and the same packet decoded and put in with the built columns.
fn old_and_new(has_sky: bool, dimension: i32, bounds: Option<WorldBounds>, build_for: Option<Env>) -> (World, World, Vec<ChunkEvent>, Vec<ChunkEvent>) {
    let src = source(has_sky);
    let p = bulk(&src, &COLS);
    let mut old = client(has_sky, dimension);
    let mut new = client(has_sky, dimension);
    if let Some(b) = bounds {
        old.set_bounds(b);
        new.set_bounds(b);
    }
    let env_now = Env { has_sky: new.has_sky_light, bounds: new.bounds() };
    let old_events = apply_chunks(&mut old, &p).expect("the old way");
    let body = wire(&p)[1..].to_vec();
    let Ok(Decoded::Bulk { p: q, mut built, env, .. }) = decode(56, &body, build_for.unwrap_or(env_now)) else { panic!("a bulk packet") };
    let mut events = Vec::new();
    for (i, column) in built.iter_mut().enumerate() {
        events.push(insert_column(&mut new, &q, i, column.take(), env).expect("a column"));
    }
    (old, new, old_events, events)
}

#[test]
fn a_column_built_by_the_decoder_is_the_column_apply_chunks_makes() {
    let (old, new, oe, ne) = old_and_new(true, 0, None, None);
    assert_eq!(oe, ne);
    same_world(&old, &new, &COLS);
}

#[test]
fn the_same_in_the_nether_without_sky_light() {
    let (old, new, oe, ne) = old_and_new(false, -1, None, None);
    assert_eq!(oe, ne);
    same_world(&old, &new, &COLS);
    assert_eq!(new.chunk(0, 0).unwrap().next_border_light_check, 0, "a chunk outside the overworld has its border-light checks started");
}

#[test]
fn the_same_in_a_world_with_bands() {
    let (old, new, oe, ne) = old_and_new(true, 0, Some(WorldBounds::TALL), None);
    assert_eq!(oe, ne);
    same_world(&old, &new, &COLS);
    assert!(new.chunk(0, 0).unwrap().ext.is_some(), "the chunk has its bands");
}

#[test]
fn columns_built_for_another_world_are_made_again_the_old_way() {
    // built with sky light for a world that has none (a respawn packet between the read and the apply)
    let wrong = Env { has_sky: true, bounds: WorldBounds::VANILLA };
    let (old, new, oe, ne) = old_and_new(false, -1, None, Some(wrong));
    assert_eq!(oe, ne);
    same_world(&old, &new, &COLS);
    // ... and for another set of bounds
    let wrong = Env { has_sky: true, bounds: WorldBounds::TALL };
    let (old, new, _, _) = old_and_new(true, 0, None, Some(wrong));
    same_world(&old, &new, &COLS);
}

#[test]
fn a_column_the_world_has_already_is_rewritten_in_place() {
    let src = source(true);
    let p = bulk(&src, &COLS);
    let (mut old, mut new) = (client(true, 0), client(true, 0));
    for w in [&mut old, &mut new] {
        // a chunk that is there, with a chest in it
        w.insert_chunk(Chunk::empty(0, 0));
        crate::net_client::chunks::set_block(w, 5, 64, 5, 54, 3);
    }
    apply_chunks(&mut old, &p).unwrap();
    let body = wire(&p)[1..].to_vec();
    let env = Env { has_sky: true, bounds: WorldBounds::VANILLA };
    let Ok(Decoded::Bulk { p: q, mut built, env, .. }) = decode(56, &body, env) else { panic!("a bulk packet") };
    for (i, column) in built.iter_mut().enumerate() {
        insert_column(&mut new, &q, i, column.take(), env).unwrap();
    }
    same_world(&old, &new, &COLS);
    assert!(new.be_list.is_empty(), "the old chunk's block entities are forgotten");
}

#[test]
fn chunk_packet_lengths_are_read_from_the_header() {
    let src = source(true);
    let packets: Vec<Vec<u8>> = vec![wire(&bulk(&src, &COLS)), wire(&bulk(&src, &[(0, 0)])), wire(&mc_server::data::chunk_packet(&src, 1, 1, true, 65535)), wire(&mc_server::data::chunk_packet(&src, 1, 0, true, 0))];
    for w in packets {
        let id = w[0];
        let body = &w[1..];
        assert_eq!(mc_net::packets::chunk_packet_len(id, body), Ok(Some(body.len())));
        // what `read` consumes
        let mut p = mc_net::create(id).expect("a packet");
        let mut r = mc_net::In::new(body);
        p.read(&mut r).expect("reads");
        assert_eq!(body.len() - r.remaining(), body.len());
        for cut in [0, 1, 6, 7, 12, 16, 17, body.len() / 2, body.len() - 1] {
            assert_eq!(mc_net::packets::chunk_packet_len(id, &body[..cut]), Ok(None), "packet {id} cut at {cut}");
        }
    }
    // a header `read` refuses
    assert_eq!(mc_net::packets::chunk_packet_len(56, &[0xff, 0xff, 0, 0, 0, 1, 0]), Err(mc_net::NetError::NegativeArraySize));
    assert!(mc_net::packets::chunk_packet_len(56, &[0, 1, 0xff, 0xff, 0xff, 0xff, 0]).is_err());
    let mut bad = vec![0u8; 17];
    bad[13..17].copy_from_slice(&(-1i32).to_be_bytes());
    assert!(mc_net::packets::chunk_packet_len(51, &bad).is_err());
}

/// A client in the play phase on a pipe the test writes the server's side of.
fn playing() -> (MemoryPipe, Remote) {
    let pipe = MemoryPipe::new();
    let mut remote = Remote::local(pipe.clone(), "Test", settings());
    remote.phase = Phase::Play;
    (pipe, remote)
}

fn loaded(events: &[Event]) -> Vec<(i32, i32)> {
    events.iter().filter_map(|e| if let Event::ChunkLoaded(x, z) = e { Some((*x, *z)) } else { None }).collect()
}

#[test]
fn a_block_change_after_a_chunk_lands_after_it_and_an_unload_after_a_load() {
    let src = source(true);
    let (pipe, mut remote) = playing();
    let mut world = client(true, 0);
    let change = mc_net::packets_gen::BlockUpdate { x: 0, y: 120, z: 0, block: 20, metadata: 0 };
    let mut stream = wire(&bulk(&src, &[(0, 0), (1, 0)]));
    stream.extend(wire(&change));
    stream.extend(wire(&mc_server::data::chunk_packet(&src, 1, 0, true, 0)));
    pipe.feed_client(stream);
    // one chunk a frame: the frame's time is spent as soon as one column is in
    let mut all = Vec::new();
    let mut seen_change_before_second_column = false;
    for frame in 0..20 {
        remote.begin_frame(Duration::ZERO);
        let ev = remote.tick(&mut world);
        all.extend(ev);
        if frame == 0 {
            assert_eq!(loaded(&all), vec![(0, 0)], "one column in the first frame");
            seen_change_before_second_column = world.get_block(0, 120, 0) == 20;
        }
        if remote.queue.is_empty() {
            break;
        }
    }
    assert!(!seen_change_before_second_column, "the block change waits behind the second column");
    assert_eq!(world.get_block(0, 120, 0), 20, "the block change landed");
    assert!(world.chunk(0, 0).is_some() && world.chunk(1, 0).is_none(), "the unload came after the load");
    assert_eq!(loaded(&all), vec![(0, 0), (1, 0)]);
    assert!(matches!(all.last(), Some(Event::ChunkUnloaded(1, 0))), "{:?}", all.len());
}

#[test]
fn between_ticks_only_chunk_packets_go_in_and_everything_else_waits_for_the_tick() {
    let src = source(true);
    let (pipe, mut remote) = playing();
    let mut world = client(true, 0);
    let change = mc_net::packets_gen::BlockUpdate { x: 0, y: 120, z: 0, block: 20, metadata: 0 };
    let mut stream = wire(&bulk(&src, &[(0, 0), (1, 0)]));
    stream.extend(wire(&change));
    stream.extend(wire(&bulk(&src, &[(0, 1)])));
    pipe.feed_client(stream);
    remote.begin_frame(Duration::MAX);
    let ev = remote.pump_chunks(&mut world);
    assert_eq!(loaded(&ev), vec![(0, 0), (1, 0)], "the packet before the block change is in");
    assert_eq!(world.get_block(0, 120, 0), 0, "the block change is not applied between ticks");
    assert!(world.chunk(0, 1).is_none(), "the chunk behind the block change waits too");
    let ev = remote.tick(&mut world);
    assert_eq!(loaded(&ev), vec![(0, 1)]);
    assert_eq!(world.get_block(0, 120, 0), 20);
}

#[test]
fn the_world_after_a_fill_is_the_same_whatever_the_frame_time() {
    let src = source(true);
    let cols: Vec<(i32, i32)> = COLS.to_vec();
    let stream = {
        let mut s = wire(&bulk(&src, &cols[..3]));
        s.extend(wire(&bulk(&src, &cols[3..])));
        s
    };
    let mut results = Vec::new();
    for budget in [Duration::MAX, Duration::from_millis(1), Duration::ZERO] {
        let (pipe, mut remote) = playing();
        let mut world = client(true, 0);
        pipe.feed_client(stream.clone());
        let mut events = Vec::new();
        for _ in 0..50 {
            remote.begin_frame(budget);
            events.extend(remote.pump_chunks(&mut world));
            events.extend(remote.tick(&mut world));
            if remote.queue.is_empty() {
                break;
            }
        }
        assert!(remote.queue.is_empty(), "everything is in");
        assert_eq!(loaded(&events), cols, "in the order it came");
        assert_eq!(remote.chunks_loaded, 4);
        results.push(world);
    }
    same_world(&results[0], &results[1], &COLS);
    same_world(&results[0], &results[2], &COLS);
}

#[test]
fn the_apply_cap_spreads_a_burst_over_frames_and_the_world_is_the_same() {
    let src = source(true);
    let cols: Vec<(i32, i32)> = COLS.to_vec();
    let stream = {
        let mut s = wire(&bulk(&src, &cols[..3]));
        s.extend(wire(&bulk(&src, &cols[3..])));
        s
    };
    let mut worlds = Vec::new();
    for cap in [u32::MAX, 2, 1] {
        let (pipe, mut remote) = playing();
        let mut world = client(true, 0);
        pipe.feed_client(stream.clone());
        remote.set_chunk_cap(cap);
        let mut events = Vec::new();
        let mut per_frame = Vec::new();
        for _ in 0..50 {
            // (an unlimited time budget: only the cap stops a frame)
            remote.begin_frame(Duration::MAX);
            let ev = if per_frame.len() % 2 == 0 { remote.pump_chunks(&mut world) } else { remote.tick(&mut world) };
            per_frame.push(loaded(&ev).len());
            events.extend(ev);
            if remote.queue.is_empty() {
                break;
            }
        }
        assert!(remote.queue.is_empty(), "everything is in (cap {cap})");
        assert!(per_frame.iter().all(|&n| n as u32 <= cap), "at most {cap} columns a frame: {per_frame:?}");
        assert_eq!(loaded(&events), cols, "in the order it came (cap {cap})");
        worlds.push(world);
    }
    same_world(&worlds[0], &worlds[1], &COLS);
    same_world(&worlds[0], &worlds[2], &COLS);
}

#[test]
fn the_backlog_stops_the_read_and_nothing_is_lost() {
    let src = source(true);
    let (pipe, mut remote) = playing();
    let mut world = client(true, 0);
    // four packets of 100 columns (the same four chunks over and over: the packets are valid, the columns are rewrites)
    let cols: Vec<(i32, i32)> = (0..100).map(|i| COLS[i % 4]).collect();
    let mut stream = Vec::new();
    for _ in 0..4 {
        stream.extend(wire(&bulk(&src, &cols)));
    }
    pipe.feed_client(stream);
    remote.begin_frame(Duration::ZERO);
    let ev = remote.pump_chunks(&mut world);
    assert_eq!(loaded(&ev).len(), 1, "one column for the frame's time");
    assert_eq!(remote.queue.len(), 3, "the read stopped at the backlog ({} columns waiting): the fourth packet is still in the buffer", remote.queued_columns);
    assert!(remote.queued_columns <= BACKLOG_COLUMNS + 100);
    // the unread rest is still there for later
    let mut total = loaded(&ev).len();
    for _ in 0..1000 {
        remote.begin_frame(Duration::MAX);
        total += loaded(&remote.pump_chunks(&mut world)).len();
        total += loaded(&remote.tick(&mut world)).len();
        if remote.queue.is_empty() && remote.queued_columns == 0 {
            break;
        }
    }
    assert_eq!(total, 400, "every column came in");
    assert_eq!(remote.chunks_loaded, 400);
}

#[test]
fn a_chunk_packet_that_does_not_read_ends_the_connection_after_the_packets_before_it() {
    let src = source(true);
    let (pipe, mut remote) = playing();
    let mut world = client(true, 0);
    let mut stream = wire(&bulk(&src, &[(0, 0)]));
    // a bulk packet with a negative count
    stream.extend([56, 0xff, 0xff, 0, 0, 0, 1, 0, 0]);
    pipe.feed_client(stream);
    let ev = remote.tick(&mut world);
    assert!(world.chunk(0, 0).is_some(), "the packet before it was applied");
    assert!(ev.iter().any(|e| matches!(e, Event::Disconnected(_))), "the connection ended");
    assert!(remote.closed());
}

#[test]
fn a_bulk_packet_whose_data_does_not_inflate_ends_the_connection() {
    let src = source(true);
    let (pipe, mut remote) = playing();
    let mut world = client(true, 0);
    let mut p = bulk(&src, &[(0, 0)]);
    // not a zlib stream
    p.compressedData = Some(vec![0x55; p.compressedData.as_ref().unwrap().len()]);
    pipe.feed_client(wire(&p));
    let ev = remote.tick(&mut world);
    assert!(world.chunk(0, 0).is_none());
    assert!(ev.iter().any(|e| matches!(e, Event::Disconnected(_))), "the connection ended");
}

/// C7 (`chunk_prep_thread`): the client relight's first light of a column, made by the decoder, is the one the main thread makes when the chunk goes in:
/// the overlay holds the same light and heights everywhere, and the same sections are marked.
#[test]
fn the_first_light_the_decoder_makes_is_the_one_the_main_thread_makes() {
    use super::chunks::insert_column_lit;
    use crate::client_light;
    for has_sky in [true, false] {
        client_light::set_option_here(Some(true));
        client_light::reset(has_sky);
        let src = source(has_sky);
        let p = bulk(&src, &COLS);
        let mut old = client(has_sky, 0);
        apply_chunks(&mut old, &p).expect("the old way");
        let a = client_light::window(0, 0, 0, 15).expect("an overlay");
        client_light::reset(has_sky);
        let mut new = client(has_sky, 0);
        let env_now = Env { has_sky, bounds: new.bounds() };
        let body = wire(&p)[1..].to_vec();
        let Ok(Decoded::Bulk { p: q, mut built, mut lit, env }) = decode(56, &body, env_now) else { panic!("a bulk packet") };
        assert!(lit.iter().all(Option::is_some), "the decoder made the light of every column");
        for (i, column) in built.iter_mut().enumerate() {
            insert_column_lit(&mut new, &q, i, column.take(), lit[i].take(), env).expect("a column");
        }
        let b = client_light::window(0, 0, 0, 15).expect("an overlay");
        for x in -16..48 {
            for z in -16..48 {
                for y in 0..256 {
                    assert_eq!(a.cell(x, y, z), b.cell(x, y, z), "light at {x} {y} {z} (sky {has_sky})");
                }
            }
        }
        assert_eq!(old.light_dirty, new.light_dirty, "the same sections are marked for the light");
        // the overlay off: nothing is prepared, and the chunks still go in
        client_light::set_option_here(Some(false));
        let Ok(Decoded::Bulk { lit, .. }) = decode(56, &body, env_now) else { panic!("a bulk packet") };
        assert!(lit.iter().all(Option::is_none));
        client_light::set_option_here(None);
    }
}

/// A voice frame of the TCP fallback reaches the voice engine in the frame's keep-alive pass, behind a backlog of chunk packets and before any tick.
#[test]
fn voice_frames_do_not_wait_behind_chunks_or_for_the_tick() {
    use mc_net::voice_packet::VoiceFrame;
    let src = source(true);
    let (pipe, mut remote) = playing();
    let cols: Vec<(i32, i32)> = (0..100).map(|i| COLS[i % 4]).collect();
    let mut stream = Vec::new();
    for _ in 0..6 {
        stream.extend(wire(&bulk(&src, &cols)));
    }
    for seq in 0..3u32 {
        let f = VoiceFrame { speaker: 7, seq, flags: 0, data: vec![1, 2, 3] };
        stream.extend(wire(&f));
    }
    let _g = crate::voice::net::test_support::serial();
    crate::voice::net::test_support::start_session();
    pipe.feed_client(stream);
    // (the decoder may be a thread: the frame loop asks every frame, the test asks until it answered)
    for _ in 0..400 {
        remote.conn.answer_keepalives();
        if crate::voice::net::test_support::tcp_in_len() >= 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(crate::voice::net::test_support::tcp_in_len(), 3, "the frames are with the voice engine before the chunks are applied");
    assert!(remote.queue.is_empty(), "nothing was queued for a tick");
    crate::voice::net::reset();
}
