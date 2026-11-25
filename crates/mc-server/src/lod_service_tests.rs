//! `MCRS|Lod` (LOD-SERVER-CACHE) end to end on a server with a saved world: the store is built from the region files and never from a loaded chunk, a client
//! that says Hello is sent the sections it asks for (surface only, in budget), a chunk saved later is announced and sent again, and off is off.

use crate::Server;
use mc_core::world::{ChunkSource, World};
use mc_net::lod_channel as lc;
use mc_net::packets::CustomPayload;
use mc_net::{In, Packet};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SEED: i64 = 7;
const VIEW: i32 = 3;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-lodsvc-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_world(dir: &Path) -> World {
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
    world.storage = Some(mc_core::world::storage::RegionStorage::new(dir.to_path_buf()));
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world
}

/// A saved flat world with the chunks `-radius..=radius` round the spawn chunk on disk; returns the spawn chunk.
fn save_world(dir: &Path, radius: i32) -> (i32, i32) {
    let mut world = new_world(dir);
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let (sx, sz) = (spawn.0 >> 4, spawn.2 >> 4);
    for dx in -radius..=radius {
        for dz in -radius..=radius {
            world.load_chunk(sx + dx, sz + dz);
        }
    }
    world.save_all_chunks().expect("the world saves");
    (sx, sz)
}

struct Stage {
    server: Server,
    idx: usize,
    center: (i32, i32),
    read: usize,
}

fn tick(s: &mut Stage) {
    s.server.tick();
    s.server.net().far_brake = Default::default();
}

fn stage(dir: &Path, far_max: i32, lod: bool) -> Stage {
    let mut world = new_world(dir);
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let mut server = Server::new(world, VIEW, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = usize::MAX;
    server.net().chunk_send_rate = 12;
    server.net().far_max = far_max;
    server.net().lod_cache = lod;
    let idx = server.login("lod");
    let eid = server.net().players[idx].eid;
    let (x, z) = match &server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
        _ => unreachable!(),
    };
    Stage { server, idx, center: ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4), read: 0 }
}

/// What the client was sent on `MCRS|Lod` since the last call, in order.
fn lod_sent(s: &mut Stage) -> Vec<lc::ToClient> {
    let mut out = Vec::new();
    let list = &s.server.net().players[s.idx].sent;
    for p in list.iter().skip(s.read) {
        if p.id != 250 {
            continue;
        }
        let Some(bytes) = p.bytes.as_deref() else { continue };
        let mut c = CustomPayload::default();
        c.read(&mut In::new(bytes)).unwrap();
        if c.channel.to_string() == lc::CHANNEL {
            out.push(lc::ToClient::decode(c.data.as_deref().unwrap()).expect("a message that decodes"));
            assert!(c.data.as_ref().unwrap().len() <= lc::MAX_PAYLOAD, "fits a plugin message");
        }
    }
    s.read = list.len();
    out
}

fn say(s: &mut Stage, m: lc::ToServer) {
    let idx = s.idx;
    s.server.net().lod_message(idx, Some(&m.encode()));
}

/// Ticks until `done` (checked after each tick) or the time is up; the worker threads run between ticks.
fn tick_until(s: &mut Stage, secs: u64, mut done: impl FnMut(&mut Stage) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        tick(s);
        if done(s) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Hello, then ticks until the Caps came.
fn hello(s: &mut Stage, distance: u16) -> lc::ToClient {
    say(s, lc::ToServer::Hello { distance_chunks: distance });
    let mut caps = None;
    assert!(tick_until(s, 30, |s| {
        caps = lod_sent(s).into_iter().find(|m| matches!(m, lc::ToClient::Caps { .. }));
        caps.is_some()
    }));
    caps.unwrap()
}

/// Ticks until the service has imported the save: a node asked for while its region is still being read is answered from what the store has after
/// `WAIT_TICKS` ticks (by design: a server tick is 50 ms), and these tests tick every 2 ms, so a loaded machine (a slow import) gets an empty
/// column (`Same`) for a node whose sections are only a moment away. One tick first: the import is planned in the first tick after the Hello.
fn settle(s: &mut Stage) {
    tick(s);
    assert!(tick_until(s, 90, |s| s.server.net().lod_idle()), "the import of the save finished");
}

/// [`ask_now`] once the save is imported.
fn ask(s: &mut Stage, nodes: &[(lc::Node, u32)]) -> Vec<lc::ToClient> {
    settle(s);
    ask_now(s, nodes)
}

/// Asks for nodes and collects everything the server answers until each node has its end or `Same`.
fn ask_now(s: &mut Stage, nodes: &[(lc::Node, u32)]) -> Vec<lc::ToClient> {
    say(s, lc::ToServer::Want { dim: 0, nodes: nodes.to_vec() });
    let want: HashSet<lc::Node> = nodes.iter().map(|n| n.0).collect();
    let mut seen: HashSet<lc::Node> = HashSet::new();
    let mut all = Vec::new();
    let ok = tick_until(s, 90, |s| {
        for m in lod_sent(s) {
            match &m {
                lc::ToClient::ColumnEnd { node, .. } => {
                    seen.insert(*node);
                }
                lc::ToClient::Same { nodes, .. } => seen.extend(nodes.iter().copied()),
                _ => {}
            }
            all.push(m);
        }
        seen.is_superset(&want)
    });
    assert!(ok, "answered {} of {} nodes", seen.len(), want.len());
    all
}

fn node_over(s: &Stage, level: u8) -> lc::Node {
    // the spawn chunk's block corner, as a node of the level
    let size = 32i32 << level;
    (level, (s.center.0 * 16).div_euclid(size), (s.center.1 * 16).div_euclid(size))
}

fn region_files(dir: &Path) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = std::fs::read_dir(dir.join("region"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn a_client_that_says_hello_is_sent_the_surface_of_the_save_and_the_world_stays_untouched() {
    let tmp = Temp::new("sent");
    save_world(&tmp.0, 6);
    let before = region_files(&tmp.0);
    let mut s = stage(&tmp.0, 12, true);
    let caps = hello(&mut s, 12);
    let lc::ToClient::Caps { world_uid, max_distance_chunks, top_level } = caps else { unreachable!() };
    assert_eq!((max_distance_chunks, top_level), (12, mc_lod::DEFAULT_TOP_LEVEL));
    assert_ne!(world_uid, 0);
    let nodes: Vec<(lc::Node, u32)> = [5u8, 2, 0].iter().map(|&l| (node_over(&s, l), 0)).collect();
    let msgs = ask(&mut s, &nodes);
    // L0 node over the spawn: the flat world's bottom layers are in the section row 0, and the bytes are the store's own, decoding to the saved blocks
    let n0 = node_over(&s, 0);
    let end = msgs
        .iter()
        .find_map(|m| match m {
            lc::ToClient::ColumnEnd { node, version, rows, .. } if *node == n0 => Some((*version, rows.clone())),
            _ => None,
        })
        .expect("the L0 column was answered with sections");
    // (row 0 holds the blocks; the seven rows above hold known air since the data audit 1115, so the mips know the real world is empty there)
    assert_eq!(end.1, (0..8).collect::<Vec<i16>>(), "row 0 has the blocks, the rows above are known air");
    let key = mc_lod::SectionKey::new(0, 0, n0.1, 0, n0.2);
    let mut frags = lc::Fragments::default();
    let mut bytes = None;
    for m in &msgs {
        if let lc::ToClient::Section { key: k, frag, frags: n, bytes: b } = m {
            if *k == key.raw() {
                bytes = frags.push(*k, *frag, *n, b.clone());
            }
        }
    }
    let sec = mc_lod::codec::decode(key, &bytes.expect("the section's bytes arrived")).expect("they decode");
    assert_eq!(mc_lod::voxel::block_id(sec.get(5, 0, 5)), 7, "bedrock at the bottom of a flat world");
    let store = s.server.net().lod_store().expect("the service runs");
    // (the rows of the column: row 0 and the known-air rows above it, each with its own version since the data audit 1115)
    let parts: Vec<(i32, u32)> = end.1.iter().filter_map(|&r| store.meta(mc_lod::SectionKey::new(0, 0, n0.1, i32::from(r), n0.2)).map(|m| (i32::from(r), m.version))).collect();
    assert_eq!(parts.len(), end.1.len(), "every row of the column is in the store");
    assert_eq!(end.0, mc_lod::column::column_version(&parts), "the column version is what the client computes from the sections");
    // the stored section is the same one
    assert_eq!(store.meta(key).map(|m| m.version), Some(sec.version()));
    // the save was only read, and the store sits under the world folder
    assert_eq!(region_files(&tmp.0), before, "nothing was written to the save");
    assert!(tmp.0.join("lod").join("version.txt").exists() && tmp.0.join("lod").join("uid.txt").exists());
    // (the world holds the same chunks as without the service)
    let on: HashSet<(i32, i32)> = s.server.world.chunk_map().keys().copied().collect();
    let ticks = s.server.net().ticks;
    let mut off = stage(&tmp.0, 12, false);
    while off.server.net().ticks < ticks {
        tick(&mut off);
    }
    let off_keys: HashSet<(i32, i32)> = off.server.world.chunk_map().keys().copied().collect();
    assert!(on.is_subset(&off_keys), "the service loaded {:?} into the world", on.difference(&off_keys).collect::<Vec<_>>());
    let st = s.server.net().lod_stats().unwrap();
    assert!(st.sections > 0 && st.columns >= 1 && st.payload_bytes > 0);
}

#[test]
fn a_node_the_client_has_current_is_answered_with_same_and_an_empty_one_too() {
    let tmp = Temp::new("same");
    save_world(&tmp.0, 6);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    let n0 = node_over(&s, 0);
    let first = ask(&mut s, &[(n0, 0)]);
    let version = first.iter().find_map(|m| if let lc::ToClient::ColumnEnd { version, .. } = m { Some(*version) } else { None }).unwrap();
    let again = ask(&mut s, &[(n0, version)]);
    assert!(again.iter().any(|m| matches!(m, lc::ToClient::Same { nodes, .. } if nodes.contains(&n0))), "the same version: nothing to send");
    assert!(!again.iter().any(|m| matches!(m, lc::ToClient::Section { .. })));
    // a node over land the save never had: nothing to have is the same as nothing there
    // (not asked from beyond the LOD distance: 12 nodes = 24 chunks off, past the 6 chunks the save has)
    let far = (0u8, n0.1 + 12, n0.2);
    let empty = ask(&mut s, &[(far, 0)]);
    assert!(empty.iter().any(|m| matches!(m, lc::ToClient::Same { nodes, .. } if nodes.contains(&far))));
}

#[test]
fn a_chunk_saved_later_is_announced_and_sent_again() {
    let tmp = Temp::new("refresh");
    let (sx, sz) = save_world(&tmp.0, 6);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    let n0 = node_over(&s, 0);
    let first = ask(&mut s, &[(n0, 0)]);
    let v0 = first.iter().find_map(|m| if let lc::ToClient::ColumnEnd { version, .. } = m { Some(*version) } else { None }).unwrap();
    // the world saves a changed chunk (a second world on the same folder: the server in this test only reads the files); the file's time moves on by a second
    std::thread::sleep(Duration::from_millis(1100));
    let mut w = new_world(&tmp.0);
    w.load_chunk(sx, sz);
    w.set_block_with_metadata(sx * 16 + 2, 2, sz * 16 + 2, 41, 0, 3);
    w.save_all_chunks().expect("saved");
    drop(w);
    let mut dirty = false;
    let ok = tick_until(&mut s, 60, |s| {
        for m in lod_sent(s) {
            if let lc::ToClient::Dirty { nodes, .. } = m {
                dirty |= nodes.contains(&n0);
            }
        }
        dirty
    });
    assert!(ok, "the node was announced as changed");
    let again = ask(&mut s, &[(n0, v0)]);
    let v1 = again.iter().find_map(|m| if let lc::ToClient::ColumnEnd { version, .. } = m { Some(*version) } else { None }).expect("sent again, not Same");
    assert_ne!(v0, v1);
    let key = mc_lod::SectionKey::new(0, 0, n0.1, 0, n0.2);
    let sec = s.server.net().lod_store().unwrap().get(key).unwrap().unwrap();
    let (lx, lz) = (((sx * 16 + 2) - n0.1 * 32) as usize, ((sz * 16 + 2) - n0.2 * 32) as usize);
    assert_eq!(mc_lod::voxel::block_id(sec.get(lx, 2, lz)), 41, "the changed block is in the store");
}

#[test]
fn off_is_off_no_store_no_thread_no_message() {
    let tmp = Temp::new("off");
    save_world(&tmp.0, 6);
    // the property off, the far ring off (nothing to cap by), and a client that never said Hello: all three are vanilla
    for (max, lod, hello_sent) in [(12, false, true), (0, true, true), (12, true, false)] {
        let mut s = stage(&tmp.0, max, lod);
        if hello_sent {
            say(&mut s, lc::ToServer::Hello { distance_chunks: 12 });
            say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, 0, 0), 0)] });
        }
        for _ in 0..100 {
            tick(&mut s);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(lod_sent(&mut s).is_empty(), "no message ({max}, {lod}, {hello_sent})");
        assert!(s.server.net().lod_svc_none(), "no service, so no thread ({max}, {lod}, {hello_sent})");
        assert!(!tmp.0.join("lod").exists(), "no store folder ({max}, {lod}, {hello_sent})");
    }
}

#[test]
fn garbage_and_a_want_for_another_dimension_are_ignored() {
    let tmp = Temp::new("junk");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 12, true);
    let idx = s.idx;
    // before any Hello: nothing is queued or answered
    s.server.net().lod_message(idx, Some(&[1, 3, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    s.server.net().lod_message(idx, Some(&[9, 9, 9]));
    s.server.net().lod_message(idx, None);
    hello(&mut s, 12);
    say(&mut s, lc::ToServer::Want { dim: -1, nodes: vec![((0, 0, 0), 0)] });
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((9, i32::MAX, i32::MIN), u32::MAX)] });
    for _ in 0..50 {
        tick(&mut s);
        std::thread::sleep(Duration::from_millis(2));
    }
    let got = lod_sent(&mut s);
    assert!(!got.iter().any(|m| matches!(m, lc::ToClient::Section { .. })), "nothing for the Nether");
}

#[test]
fn the_budget_caps_what_a_tick_sends_and_the_brake_stops_it() {
    let tmp = Temp::new("budget");
    save_world(&tmp.0, 8);
    let mut s = stage(&tmp.0, 14, true);
    hello(&mut s, 14);
    // every level-0 node round the spawn: many columns, each a section or more
    let (cx, cz) = (s.center.0 * 16 / 32, s.center.1 * 16 / 32);
    let nodes: Vec<(lc::Node, u32)> = (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| ((0u8, cx + dx, cz + dz), 0))).collect();
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: nodes.clone() });
    // count the sections and bytes of every tick until the answers are all out
    let mut per_tick: Vec<(usize, usize)> = Vec::new();
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        let before = s.server.net().players[s.idx].sent.len();
        tick(&mut s);
        let sent = lod_sent(&mut s);
        let sections = sent.iter().filter(|m| matches!(m, lc::ToClient::Section { .. })).count();
        let bytes: usize = s.server.net().players[s.idx].sent.iter().skip(before).filter(|p| p.id == 250).map(|p| p.len).sum();
        per_tick.push((sections, bytes));
        let done = s.server.net().lod_idle() && s.server.net().lod_stats().is_some_and(|t| t.nodes_read as usize >= nodes.len()) && sections == 0;
        if done || Instant::now() > end {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let total: usize = per_tick.iter().map(|p| p.0).sum();
    assert!(total > 0, "something was sent");
    assert!(per_tick.iter().all(|&(sec, bytes)| sec <= super::lod_service::SECTIONS_PER_TICK + 1 && bytes <= 2 * super::lod_service::BYTES_PER_TICK), "at most the caps a tick: {per_tick:?}");
    // fully braked: nothing new is read or sent
    s.server.net().far_brake = Default::default();
    for _ in 0..120 {
        s.server.net().far_brake.tick(400.0);
    }
    let reads = s.server.net().lod_stats().unwrap().nodes_read;
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx + 4, cz), 0)] });
    for _ in 0..20 {
        s.server.tick();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(s.server.net().lod_stats().unwrap().nodes_read, reads, "braked: no new read");
}

fn queued(s: &mut Stage) -> usize {
    let idx = s.idx;
    s.server.net().players[idx].lod.queued_len()
}

#[test]
fn a_flood_of_wants_in_one_tick_is_cut_and_asking_again_is_cheap_and_bounded() {
    let tmp = Temp::new("flood");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    // let what the Hello started settle: nothing is wanted yet
    assert_eq!(queued(&mut s), 0);
    // 40 messages of one new node each in the same tick: only the first MAX_WANTS_PER_TICK count
    let (cx, cz) = (s.center.0.div_euclid(2), s.center.1.div_euclid(2));
    for i in 0..40 {
        say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx - 10 + i, cz), 0)] });
    }
    assert_eq!(queued(&mut s), crate::lod_service::MAX_WANTS_PER_TICK as usize);
    // the next tick has its own allowance
    s.server.tick();
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx, cz + 10), 0)] });
    assert!(queued(&mut s) >= 1);
    // one message that lists one node 1024 times: one entry (the older one answers it), and the scan of the list is bounded
    let before = queued(&mut s);
    s.server.tick();
    let dup = vec![((0, cx + 12, cz + 12), 0); lc::MAX_NODES];
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: dup });
    assert!(queued(&mut s) <= before + 1, "{} -> {}", before, queued(&mut s));
}

#[test]
fn a_node_at_i32_min_is_not_queued() {
    let tmp = Temp::new("min");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, i32::MIN, 0), 0), ((0, 0, i32::MIN), 0), ((0, 1 << 20, 0), 0), ((0, -(1 << 20), 0), 0)] });
    assert_eq!(queued(&mut s), 0, "outside the section key's range");
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, (1 << 20) - 1, -((1 << 20) - 1)), 0)] });
    // (the last node inside the key's range is far from the player: not taken either, see `a_want_far_from_the_player_is_not_taken`)
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, (1 << 20) - 1, -((1 << 20) - 1)), 0)] });
    assert_eq!(queued(&mut s), 0);
    let (cx, cz) = (s.center.0.div_euclid(2), s.center.1.div_euclid(2));
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx, cz), 0)] });
    assert_eq!(queued(&mut s), 1, "a node over the player is");
}

#[test]
fn a_want_far_from_the_player_is_not_taken() {
    let tmp = Temp::new("far");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    let (cx, cz) = (s.center.0.div_euclid(2), s.center.1.div_euclid(2));
    // 12 chunks of LOD distance + HELD_MARGIN: 28 chunks = 14 nodes
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx + 40, cz), 0), ((0, cx, cz - 500), 0), ((3, 9000, 9000), 0)] });
    assert_eq!(queued(&mut s), 0);
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![((0, cx + 12, cz), 0), ((0, cx - 12, cz), 0)] });
    assert_eq!(queued(&mut s), 2);
}

#[test]
fn asking_again_keeps_the_tick_of_the_first_ask() {
    let tmp = Temp::new("reask");
    save_world(&tmp.0, 4);
    let mut s = stage(&tmp.0, 12, true);
    hello(&mut s, 12);
    let (cx, cz) = (s.center.0.div_euclid(2), s.center.1.div_euclid(2));
    let node = (0u8, cx + 5, cz);
    // (the braked server reads nothing: the node stays in the queue)
    for _ in 0..120 {
        s.server.net().far_brake.tick(400.0);
    }
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![(node, 1)] });
    let first = s.server.net().players[s.idx].lod.queue_ticks();
    assert_eq!(first.len(), 1);
    for _ in 0..5 {
        s.server.tick();
    }
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: vec![(node, 2)] });
    let again = s.server.net().players[s.idx].lod.queue_ticks();
    assert_eq!(again.len(), 1, "one entry");
    assert_eq!(again[0].1, first[0].1, "the first ask's tick stays");
    assert!(s.server.net().ticks > first[0].1);
}

/// The nodes of a 7x7 square round the player (level 0), asked for with nothing held.
fn square_wants(s: &Stage) -> Vec<(lc::Node, u32)> {
    let (cx, cz) = (s.center.0.div_euclid(2), s.center.1.div_euclid(2));
    (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| ((0u8, cx + dx, cz + dz), 0))).collect()
}

fn reads_pending(s: &mut Stage) -> usize {
    let idx = s.idx;
    s.server.net().players[idx].lod.reads_pending()
}

/// Ticks (no brake reset) until every node has its end or `Same`.
fn collect_answers(s: &mut Stage, want: &HashSet<lc::Node>) -> bool {
    let mut seen: HashSet<lc::Node> = HashSet::new();
    tick_until(s, 60, |s| {
        for m in lod_sent(s) {
            match m {
                lc::ToClient::ColumnEnd { node, .. } => {
                    seen.insert(node);
                }
                lc::ToClient::Same { nodes, .. } => seen.extend(nodes),
                _ => {}
            }
        }
        seen.is_superset(want)
    })
}

#[test]
fn a_respawn_in_the_same_dimension_does_not_lose_the_reads_under_way() {
    let tmp = Temp::new("respawn");
    save_world(&tmp.0, 8);
    let mut s = stage(&tmp.0, 14, true);
    hello(&mut s, 14);
    settle(&mut s);
    let nodes = square_wants(&s);
    assert!(nodes.len() > crate::lod_service::MAX_INFLIGHT);
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: nodes.clone() });
    assert!(tick_until(&mut s, 30, |s| reads_pending(s) > 0 || s.server.net().lod_stats().is_some_and(|t| t.nodes_read > 0)));
    // the player dies and respawns in the same dimension (a new entity id) in the very next tick
    let (idx, eid) = (s.idx, s.server.net().players[s.idx].eid);
    let t = s.server.net().ticks + 1;
    assert!(s.server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    s.server.queue_incoming(idx, t, vec![205, 1]);
    tick(&mut s);
    assert_ne!(s.server.net().players[idx].eid, eid, "the respawn gave a new entity id");
    let want: HashSet<lc::Node> = nodes.iter().map(|n| n.0).collect();
    assert!(collect_answers(&mut s, &want), "every node is answered after the respawn");
    assert_eq!(reads_pending(&mut s), 0, "no read slot is held for good");
}

#[test]
fn reads_finished_while_the_brake_is_high_are_claimed_and_the_player_keeps_its_slots() {
    let tmp = Temp::new("brakeclaim");
    save_world(&tmp.0, 8);
    let mut s = stage(&tmp.0, 14, true);
    hello(&mut s, 14);
    settle(&mut s);
    let nodes = square_wants(&s);
    say(&mut s, lc::ToServer::Want { dim: 0, nodes: nodes.clone() });
    assert!(tick_until(&mut s, 30, |s| reads_pending(s) > 0));
    // the server lags from now on: the reads under way finish, and nothing new is started or sent
    for _ in 0..120 {
        s.server.net().far_brake.tick(400.0);
    }
    let reads = s.server.net().lod_stats().unwrap().nodes_read;
    let mut claimed = false;
    for _ in 0..200 {
        s.server.tick();
        std::thread::sleep(Duration::from_millis(2));
        if reads_pending(&mut s) == 0 {
            claimed = true;
            break;
        }
    }
    assert!(claimed, "the finished reads were taken in the braked ticks");
    assert_eq!(s.server.net().lod_stats().unwrap().nodes_read, reads, "and nothing new was started");
    // the brake is over: the rest is read and everything arrives
    s.server.net().far_brake = Default::default();
    let want: HashSet<lc::Node> = nodes.iter().map(|n| n.0).collect();
    assert!(collect_answers(&mut s, &want));
}

/// Audit S5: the first LOD player of a world does not make the tick thread open the store (an old store is deleted there, a big one scanned): the service is
/// made on a thread of its own and the Hello is answered when it is there.
#[test]
fn the_store_is_opened_off_the_tick_thread() {
    let tmp = Temp::new("openbg");
    save_world(&tmp.0, 2);
    // a store of another format: opening it empties it
    let old = tmp.0.join("lod");
    std::fs::create_dir_all(old.join("d0")).unwrap();
    std::fs::write(old.join("version.txt"), "an older format\n").unwrap();
    std::fs::write(old.join("d0").join("r.0.0.lod"), b"junk").unwrap();
    let mut s = stage(&tmp.0, 12, true);
    say(&mut s, lc::ToServer::Hello { distance_chunks: 12 });
    tick(&mut s);
    assert!(s.server.net().lod_svc_none(), "the first tick only started the opening");
    assert!(!s.server.net().lod_idle(), "and the service is not idle while it opens");
    let mut caps = false;
    assert!(tick_until(&mut s, 30, |s| {
        caps |= lod_sent(s).iter().any(|m| matches!(m, lc::ToClient::Caps { .. }));
        caps
    }));
    assert!(!s.server.net().lod_svc_none());
    assert!(!old.join("d0").join("r.0.0.lod").exists(), "the old store was emptied");
}

/// The channel's VERSION must move with the codec FORMAT (the sections go out as the store's own bytes): a peer of another codec
/// format ignores every message, so it gets (and is sent) no LOD data instead of sections it cannot decode.
#[test]
fn the_channel_version_is_not_older_than_the_codec_format() {
    const { assert!(lc::VERSION >= mc_lod::codec::FORMAT, "bump mc_net::lod_channel::VERSION with mc_lod::codec::FORMAT") };
    // a Hello of the previous channel version is not a Hello
    assert_eq!(lc::ToServer::decode(&[lc::VERSION - 1, 1, 0, 80]), None);
}
