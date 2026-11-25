//! SHARED-CHUNK-PACKETS end to end: players that load the same area get the same bytes, with the memo and without it (the same bytes as
//! before the memo); a block change, a light-only change and a changed band section reach a player that comes after the cache was filled; the
//! memo is bounded and a lone player never touches it.

use crate::Server;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::WorldBounds;

const SEED: i64 = 11;
const VIEW: i32 = 3;

fn flat_server(share: bool) -> Server {
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let mut server = Server::new(world, VIEW, 20, 0);
    let net = server.net();
    net.arbitrary_attr_hashes = true;
    net.keep_bytes_up_to = usize::MAX;
    net.shared_chunk_packets = share;
    server
}

/// What player `idx` was sent of the world's data (chunks 51 and 56, block changes 52 and 53) as (id, length, hash), in order.
fn log(server: &mut Server, idx: usize) -> Vec<(u8, usize, i64)> {
    server.net().players[idx].sent.iter().filter(|s| matches!(s.id, 51 | 52 | 53 | 56)).map(|s| (s.id, s.len, s.hash)).collect()
}

/// The bulk chunk packets (56) of a player: (length, hash).
fn bulks(server: &mut Server, idx: usize) -> Vec<(usize, i64)> {
    server.net().players[idx].sent.iter().filter(|s| s.id == 56).map(|s| (s.len, s.hash)).collect()
}

fn ticks(server: &mut Server, n: usize) {
    for _ in 0..n {
        server.tick();
    }
}

/// Three players join together, a block is changed, a fourth joins, a light value is changed (nothing else), a fifth joins. Everyone's whole
/// packet log, and the stats of the memo.
struct Outcome {
    logs: Vec<Vec<(u8, usize, i64)>>,
    bulks: Vec<Vec<(usize, i64)>>,
    stats: crate::shared_chunks::MemoStats,
}

fn scenario(share: bool) -> Outcome {
    let mut server = flat_server(share);
    let spawn = server.world.spawn_point;
    let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
    let mut idxs = Vec::new();
    for name in ["a", "b", "c"] {
        idxs.push(server.login(name));
    }
    ticks(&mut server, 16);
    // a block change in the spawn chunk
    let tk = server.net().ticks + 1;
    server.world_edit_at(tk, |w| {
        w.set_block_with_metadata(spawn.0 + 1, 12, spawn.2 + 1, 1, 0, 3);
    });
    ticks(&mut server, 2);
    idxs.push(server.login("d"));
    ticks(&mut server, 16);
    // light only: the block light of a section, written under the engine's feet (no block, no packet of the chunk map)
    {
        let c = server.world.chunk_mut(sx + 1, sz).expect("the chunk is loaded");
        c.sections[0].as_mut().expect("section 0").block_light[100] = 0x5f;
    }
    idxs.push(server.login("e"));
    ticks(&mut server, 16);
    let stats = server.net().chunk_memo.stats();
    Outcome { logs: idxs.iter().map(|&i| log(&mut server, i)).collect(), bulks: idxs.iter().map(|&i| bulks(&mut server, i)).collect(), stats }
}

#[test]
fn players_loading_the_same_area_get_the_same_bytes_and_the_bytes_of_no_sharing() {
    let on = scenario(true);
    let off = scenario(false);
    // the first three joined together: their chunk packets are the same bytes
    assert!(on.bulks[0].len() >= 5, "the view arrives in several bulk packets ({})", on.bulks[0].len());
    assert_eq!(on.bulks[0], on.bulks[1]);
    assert_eq!(on.bulks[0], on.bulks[2]);
    // and the whole stream of every player is what it was before the memo
    for (i, (a, b)) in on.logs.iter().zip(&off.logs).enumerate() {
        assert_eq!(a, b, "player {i}: the packets differ with the memo");
    }
    assert!(on.stats.hits >= 8, "players shared compressions: {:?}", on.stats);
    // (flat chunks far from each other are the same bytes too: few distinct inputs)
    assert!(on.stats.misses >= 1, "the first of them compressed: {:?}", on.stats);
    assert_eq!(off.stats.hits + off.stats.misses, 0, "off: the memo is never asked");
}

#[test]
fn a_block_change_and_a_light_only_change_reach_the_players_that_come_after() {
    let on = scenario(true);
    // d joined after the block change: its chunk packets are not c's (the changed chunk is in them)
    assert_eq!(on.bulks[2].len(), on.bulks[3].len(), "the same grouping");
    let changed: Vec<usize> = (0..on.bulks[2].len()).filter(|&i| on.bulks[2][i] != on.bulks[3][i]).collect();
    assert!(!changed.is_empty(), "the block change is in d's chunk packets");
    assert!(changed.len() <= 2, "only the packet with the changed chunk differs ({changed:?})");
    // e joined after the light-only change: not d's either
    assert_eq!(on.bulks[3].len(), on.bulks[4].len());
    let lit: Vec<usize> = (0..on.bulks[3].len()).filter(|&i| on.bulks[3][i] != on.bulks[4][i]).collect();
    assert!(!lit.is_empty(), "the light change is in e's chunk packets");
    assert!(lit.len() <= 2, "only the packet with that chunk differs ({lit:?})");
    // (the off arm of the other test shows every byte of each is the unshared one)
}

#[test]
fn a_lone_player_never_touches_the_memo_and_the_memo_lets_go_of_old_entries() {
    let mut server = flat_server(true);
    let a = server.login("solo");
    ticks(&mut server, 16);
    assert!(!bulks(&mut server, a).is_empty());
    let net = server.net();
    assert!(net.chunk_memo.is_empty() && net.chunk_memo.stats().misses == 0 && net.chunk_memo.stats().hits == 0);
    // a second player: now chunks are recorded
    server.login("two");
    ticks(&mut server, 16);
    assert!(!server.net().chunk_memo.is_empty());
    let peak = server.net().chunk_memo.stats().peak_bytes;
    assert!(peak > 0 && peak < crate::shared_chunks::CAP_BYTES, "bounded: {peak}");
    // nothing is sent for a long time: the entries expire
    ticks(&mut server, crate::shared_chunks::TTL_TICKS as usize + 5);
    assert!(server.net().chunk_memo.is_empty(), "{} entries left", server.net().chunk_memo.len());
    assert_eq!(server.net().chunk_memo.bytes(), 0);
}

/// The band sections of a column (protocol v2) for three players: the same bytes; then one block of a section changes, and a fourth player
/// is sent the sections: the new bytes, as an unshared server would send them.
#[test]
fn band_sections_are_shared_and_follow_a_change() {
    fn run(share: bool) -> (Vec<Vec<u8>>, crate::shared_chunks::MemoStats) {
        let mut server = flat_server(share);
        server.world.set_bounds(WorldBounds::TALL);
        let spawn = server.world.spawn_point;
        let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
        let mut idxs = Vec::new();
        for name in ["a", "b", "c"] {
            idxs.push(server.login(name));
        }
        ticks(&mut server, 4);
        let (x, z) = (sx * 16 + 5, sz * 16 + 5);
        // a section in the high band (y 300: section 18) and one in the deep (y -40: section -3)
        server.world.set_block_with_metadata(x, 300, z, 1, 0, 3);
        server.world.set_block_with_metadata(x + 1, -40, z, 7, 0, 3);
        let send = |server: &mut Server, idx: usize| {
            server.with_net(|net, world| net.send_band_sections(world, idx, (sx, sz), &[-3, 18]));
        };
        for &i in &idxs {
            send(&mut server, i);
        }
        server.world.set_block_with_metadata(x + 2, 300, z, 4, 0, 3);
        idxs.push(server.login("d"));
        let d = *idxs.last().unwrap();
        send(&mut server, d);
        let stats = server.net().band_memo.stats();
        let mut out = Vec::new();
        for &i in &idxs {
            let p = server.net().players[i].sent.iter().rev().find(|s| s.id == 240).expect("band sections were sent");
            out.push(p.bytes.clone().unwrap());
        }
        // what the last one got decodes to the world's sections as they are now
        {
            let mut p = mc_net::proto2::BandSections::default();
            mc_net::Packet::read(&mut p, &mut mc_net::In::new(&out[3])).expect("decodes");
            let secs = p.sections().expect("inflates");
            let high = &secs.iter().find(|(sy, _)| *sy == 18).expect("the high section").1;
            assert_eq!(high.blocks[(12 << 8) | (5 << 4) | 7], 4, "the changed block is in the packet");
        }
        (out, stats)
    }
    let (on, stats) = run(true);
    let (off, off_stats) = run(false);
    assert_eq!(on[0], on[1]);
    assert_eq!(on[0], on[2]);
    assert_ne!(on[0], on[3], "the change reached d");
    assert_eq!(on, off, "the bytes are the unshared ones");
    assert!(stats.hits >= 2, "{stats:?}");
    assert_eq!(off_stats.hits + off_stats.misses, 0);
}

/// AUDIT-0721 (3): a plateau at exactly y 255 has no high section to send; the window's list for section 16 then carries an open-sky air section as
/// the "nothing above" marker (the client waits for the band otherwise). A column with a peak sends its real section and is no longer bare.
#[test]
fn a_bare_high_band_is_sent_as_an_open_sky_marker_section() {
    let mut server = flat_server(false);
    server.world.set_bounds(WorldBounds::TALL);
    let spawn = server.world.spawn_point;
    let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
    let idx = server.login("a");
    ticks(&mut server, 4);
    let (x, z) = (sx * 16 + 5, sz * 16 + 5);
    server.world.set_block_with_metadata(x, 255, z, 1, 0, 3);
    server.with_net(|net, world| net.send_band_sections(world, idx, (sx, sz), &[16]));
    let p = server.net().players[idx].sent.iter().rev().find(|s| s.id == 240).expect("the marker was sent");
    let mut pkt = mc_net::proto2::BandSections::default();
    mc_net::Packet::read(&mut pkt, &mut mc_net::In::new(p.bytes.as_ref().unwrap())).expect("decodes");
    let secs = pkt.sections().expect("inflates");
    assert_eq!(secs.len(), 1);
    let (sy, marker) = &secs[0];
    assert_eq!(*sy, 16);
    assert!(marker.is_empty(), "air");
    assert!(marker.sky_light.as_ref().is_some_and(|s| s.iter().all(|&b| b == 0xFF)), "open sky");
    // the server's own chunk was not given a section by it
    assert!(server.world.chunk(sx, sz).unwrap().section_at(256).is_none());
    // a peak over the ceiling: the real section
    server.world.set_block_with_metadata(x, 300, z, 1, 0, 3);
    server.with_net(|net, world| net.send_band_sections(world, idx, (sx, sz), &[16, 18]));
    let p = server.net().players[idx].sent.iter().rev().find(|s| s.id == 240).unwrap();
    let mut pkt = mc_net::proto2::BandSections::default();
    mc_net::Packet::read(&mut pkt, &mut mc_net::In::new(p.bytes.as_ref().unwrap())).unwrap();
    let ys: Vec<i32> = pkt.sections().unwrap().iter().map(|(sy, _)| *sy).collect();
    // (section 16 may come too: the peak's shadow gives it real light; what matters is that the real section 18 is sent and the column is not "bare")
    assert!(ys.contains(&18), "{ys:?}");
    assert!(!server.world.chunk(sx, sz).unwrap().high_band_bare());
}
