//! The far ring (SRV-RD) end to end on a server with a saved world: which chunks reach the client, that none is loaded into the world or
//! generated, the brake, the hand-over between the real view and the ring, and that off is off.

use crate::Server;
use mc_core::world::{ChunkSource, World};
use mc_net::far_ring as fr;
use mc_net::packets::{CustomPayload, WorldChunk, WorldChunks};
use mc_net::{In, Packet};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) const SEED: i64 = 7;
pub(crate) const VIEW: i32 = 3;

pub(crate) struct Temp(pub(crate) PathBuf);
impl Temp {
    pub(crate) fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-farring-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn new_world(dir: &Path) -> World {
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
    world.storage = Some(mc_core::world::storage::RegionStorage::new(dir.to_path_buf()));
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world
}

/// A saved flat world with the chunks `-radius..=radius` round the spawn chunk on disk (their populate ring too); returns the spawn chunk.
pub(crate) fn save_world(dir: &Path, radius: i32) -> (i32, i32) {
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

pub(crate) struct Stage {
    pub(crate) server: Server,
    pub(crate) idx: usize,
    pub(crate) center: (i32, i32),
    /// The brake test lets the brake follow the ticks it is given; every other test runs unbraked.
    pub(crate) keep_brake: bool,
}

/// One server tick. The brake follows the real time of a tick (mean over 20 above 38 ms pulls the ring in), so on a PC busy with other tests the ring
/// would shrink and these tests would see a different ring; the brake is reset after each tick unless the test is about it.
pub(crate) fn tick(s: &mut Stage) {
    s.server.tick();
    if !s.keep_brake {
        s.server.net().far_brake = Default::default();
    }
}

/// A server on the saved world in `dir`, view `VIEW`, one player; `max` = `max-lod-render-distance`, `rd` = the client's render distance.
pub(crate) fn stage(dir: &Path, max: i32, rd: i32, register: bool) -> Stage {
    let mut world = new_world(dir);
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let mut server = Server::new(world, VIEW, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = usize::MAX;
    server.net().chunk_send_rate = 12;
    server.net().far_max = max;
    server.net().far_threads = 2;
    let idx = server.login("far");
    server.net().players[idx].far.registered = register;
    server.net().players[idx].far.client_rd = rd;
    let eid = server.net().players[idx].eid;
    let (x, z) = match &server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
        _ => unreachable!(),
    };
    Stage { server, idx, center: ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4), keep_brake: false }
}

/// What the client was sent, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Got {
    Mark(fr::Mark, Vec<(i32, i32)>),
    /// A bulk packet: its chunks.
    Bulk(Vec<(i32, i32)>),
    Unload(i32, i32),
}

pub(crate) fn got(s: &mut Stage, from: usize) -> Vec<Got> {
    let mut out = Vec::new();
    for p in s.server.net().players[s.idx].sent.iter().skip(from) {
        let Some(bytes) = p.bytes.as_deref() else { continue };
        match p.id {
            250 => {
                let mut c = CustomPayload::default();
                c.read(&mut In::new(bytes)).unwrap();
                if c.channel.to_string() == fr::CHANNEL {
                    if let Some((k, v)) = fr::decode(c.data.as_deref().unwrap()) {
                        out.push(Got::Mark(k, v));
                    }
                }
            }
            56 => {
                let mut w = WorldChunks::default();
                w.read(&mut In::new(bytes)).unwrap();
                let (xs, zs) = (w.chunkX.unwrap(), w.chunkZ.unwrap());
                out.push(Got::Bulk(xs.into_iter().zip(zs).collect()));
            }
            51 => {
                let mut w = WorldChunk::default();
                w.read(&mut In::new(bytes)).unwrap();
                if w.full && w.sectionsWithData == 0 {
                    out.push(Got::Unload(w.chunkX, w.chunkZ));
                }
            }
            _ => {}
        }
    }
    out
}

fn loaded_keys(s: &Stage) -> HashSet<(i32, i32)> {
    s.server.world.chunk_map().keys().copied().collect()
}

/// The ring loaded nothing into the world: the same world, player and ticks without the ring (`max-lod-render-distance` 0) hold the same chunks. (The
/// world loads some of its own: the spawn search, the real view and what the performance layer reads ahead.)
fn assert_ring_loaded_nothing(dir: &Path, s: &mut Stage, rd: i32) {
    let ticks = s.server.net().ticks + 40;
    while s.server.net().ticks < ticks {
        tick(s);
        std::thread::sleep(Duration::from_millis(1));
    }
    let on = loaded_keys(s);
    let mut off = stage(dir, 0, rd, true);
    assert_eq!(off.center, s.center, "the same world puts the player in the same chunk");
    while off.server.net().ticks < ticks {
        tick(&mut off);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(off.server.net().far_stats.reads, 0);
    let off_keys = loaded_keys(&off);
    let extra: Vec<(i32, i32)> = on.difference(&off_keys).copied().collect();
    assert!(extra.is_empty(), "the ring made the world load {} chunks: {extra:?} (on {}, off {})", extra.len(), on.len(), off_keys.len());
}

pub(crate) fn sent_len(s: &mut Stage) -> usize {
    s.server.net().players[s.idx].sent.len()
}

/// Ticks until `done` (checked after each tick) or the time is up; the reader threads run between ticks.
pub(crate) fn tick_until(s: &mut Stage, secs: u64, mut done: impl FnMut(&mut Stage) -> bool) -> bool {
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

/// The keys of the chunks sent as far chunks: a marker's keys, then the bulk packets that follow it.
pub(crate) fn far_keys(list: &[Got]) -> HashSet<(i32, i32)> {
    let mut out = HashSet::new();
    let mut expect: HashSet<(i32, i32)> = HashSet::new();
    for g in list {
        match g {
            Got::Mark(fr::Mark::Expect, keys) => expect.extend(keys.iter().copied()),
            Got::Bulk(keys) => {
                for k in keys {
                    if expect.remove(k) {
                        out.insert(*k);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn cells(center: (i32, i32), radius: i32) -> HashSet<(i32, i32)> {
    fr::ring_cells(center, VIEW, radius).into_iter().collect()
}

#[test]
fn the_saved_chunks_past_the_view_reach_the_client_and_never_enter_the_world() {
    let tmp = Temp::new("ring");
    save_world(&tmp.0, 16);
    let mut s = stage(&tmp.0, 12, 24, true);
    let want = cells(s.center, 12);
    assert!(tick_until(&mut s, 60, |s| s.server.net().players[s.idx].pending_chunks.is_empty()));
    let ok = tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len());
    assert!(ok, "only {} of {} far chunks", s.server.net().far_stats.sent, want.len());
    let list = got(&mut s, 0);
    assert_eq!(far_keys(&list), want, "exactly the ring: past the view {VIEW}, up to min(max 12, render distance 24)");
    // every announced chunk is announced before its packet, and the real view came first
    let first_far = list.iter().position(|g| matches!(g, Got::Mark(fr::Mark::Expect, _))).unwrap();
    let real_before: HashSet<(i32, i32)> = list[..first_far].iter().filter_map(|g| if let Got::Bulk(k) = g { Some(k.clone()) } else { None }).flatten().collect();
    assert!(real_before.len() >= ((2 * VIEW + 1) * (2 * VIEW + 1)) as usize, "the real view is sent before any far chunk ({})", real_before.len());
    let (cx, cz) = s.center;
    assert_ring_loaded_nothing(&tmp.0, &mut s, 24);
    // the data is the save's
    let (x, z) = (cx + 9, cz - 7);
    let disk = mc_core::blend::read_chunk_from_disk(&tmp.0, x, z).expect("saved");
    let (expected, secs, _) = crate::data::write_chunk_data(&disk, true, 65535, true);
    let pkt = s.server.net().players[s.idx]
        .sent
        .iter()
        .filter(|p| p.id == 56)
        .filter_map(|p| {
            let mut w = WorldChunks::default();
            w.read(&mut In::new(p.bytes.as_deref()?)).ok()?;
            (w.chunkX.as_ref()?[0] == x && w.chunkZ.as_ref()?[0] == z).then_some(w)
        })
        .next()
        .expect("that chunk was sent");
    assert_eq!(pkt.sections.as_ref().unwrap()[0], secs);
    assert_eq!(pkt.data.as_ref().unwrap()[0].as_deref(), Some(expected.as_slice()), "the bytes of the saved chunk");
}

#[test]
fn a_chunk_the_save_lacks_is_skipped_and_nothing_is_generated() {
    let tmp = Temp::new("absent");
    save_world(&tmp.0, 6);
    let before = region_files(&tmp.0);
    let mut s = stage(&tmp.0, 14, 14, true);
    let have_on_disk: HashSet<(i32, i32)> = cells(s.center, 14).into_iter().filter(|&(x, z)| mc_core::blend::read_chunk_from_disk(&tmp.0, x, z).is_some_and(|c| c.terrain_populated)).collect();
    assert!(have_on_disk.len() > 50 && have_on_disk.len() < cells(s.center, 14).len(), "a partly saved ring ({})", have_on_disk.len());
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= have_on_disk.len()));
    // let the misses come back too
    tick_until(&mut s, 3, |s| s.server.net().far_stats.absent > 0 && s.server.net().far_pool_idle());
    assert_eq!(far_keys(&got(&mut s, 0)), have_on_disk, "the chunks the save holds, and no other");
    assert!(s.server.net().far_stats.absent > 0, "the misses were looked at");
    assert_ring_loaded_nothing(&tmp.0, &mut s, 14);
    // nothing was written to the save by the ring
    assert_eq!(region_files(&tmp.0), before);
}

fn region_files(dir: &Path) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = std::fs::read_dir(dir.join("region"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect())
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn off_is_vanilla_no_marker_no_read_no_extra_chunk() {
    let tmp = Temp::new("off");
    save_world(&tmp.0, 10);
    // the setting 0, a client that did not register, and a client that never told its render distance: all three are vanilla
    for (max, rd, register) in [(0, 20, true), (12, 20, false), (12, 0, true)] {
        let mut s = stage(&tmp.0, max, rd, register);
        for _ in 0..200 {
            tick(&mut s);
            std::thread::sleep(Duration::from_millis(1));
        }
        let list = got(&mut s, 0);
        assert!(!list.iter().any(|g| matches!(g, Got::Mark(..))), "no MCRS|Far marker ({max}, {rd}, {register})");
        let stats = s.server.net().far_stats;
        assert_eq!((stats.reads, stats.sent), (0, 0), "nothing read or sent ({max}, {rd}, {register})");
        let mut chunks = HashSet::new();
        for g in &list {
            if let Got::Bulk(k) = g {
                chunks.extend(k.iter().copied());
            }
        }
        assert_eq!(chunks.len(), ((2 * VIEW + 1) * (2 * VIEW + 1)) as usize, "just the real view");
        assert!(s.server.net().far_pool_none(), "no reader thread was made");
    }
}

#[test]
fn the_ring_is_pulled_in_while_ticks_run_long_and_lets_out_after() {
    let tmp = Temp::new("brake");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    s.keep_brake = true;
    // the real view first
    assert!(tick_until(&mut s, 60, |s| s.server.net().players[s.idx].pending_chunks.is_empty()));
    for _ in 0..120 {
        s.server.net().far_brake.tick(400.0);
    }
    assert_eq!(s.server.net().far_brake.level(), fr::Brake::MAX_LEVEL);
    let reads_before = s.server.net().far_stats.reads;
    for _ in 0..15 {
        tick(&mut s);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(s.server.net().far_stats.reads, reads_before, "fully braked: nothing is asked for");
    assert_eq!(s.server.net().far_stats.sent, 0);
    // half braked: only a smaller ring
    s.server.net().far_brake = Default::default();
    for _ in 0..4 * 10 {
        s.server.net().far_brake.tick(400.0);
    }
    let level = s.server.net().far_brake.level();
    assert!(level > 0 && level < fr::Brake::MAX_LEVEL, "partly braked ({level})");
    let allowed = s.server.net().far_brake.allowed(VIEW, 10);
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.sent > 40));
    for k in far_keys(&got(&mut s, 0)) {
        assert!(fr::distance(s.center, k.0, k.1) <= allowed, "{k:?} is past the pulled-in ring {allowed}");
    }
    // the load is over
    s.server.net().far_brake = Default::default();
    let want = cells(s.center, 10).len() as u64;
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent >= want), "the full ring after the brake is released");
}

/// Audit 1115 #3: a column the far ring keeps loses its Deep / High sections by `BandUnload` before the server forgets them.
#[test]
fn a_demoted_column_unloads_its_band_sections() {
    let tmp = Temp::new("bands");
    save_world(&tmp.0, 22);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let new_center = (s.center.0 + 6, s.center.1);
    let col = (-VIEW..=VIEW)
        .flat_map(|dx| (-VIEW..=VIEW).map(move |dz| (s.center.0 + dx, s.center.1 + dz)))
        .find(|&(x, z)| fr::distance(new_center, x, z) > VIEW && fr::distance(new_center, x, z) <= 10)
        .expect("a column that is demoted");
    // the client holds the sections -1 and 16 of it (bit `sy + 8`)
    let idx = s.idx;
    s.server.net().players[idx].v2.sent.insert(col, (1u64 << 7) | (1u64 << 24));
    let mark = sent_len(&mut s);
    let eid = s.server.net().players[idx].eid;
    s.server.with_net(|net, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x += 6.0 * 16.0;
        }
        net.chunk_map_move_player(world, eid);
    });
    let unloads: Vec<mc_net::proto2::BandUnload> = s.server.net().players[idx]
        .sent
        .iter()
        .skip(mark)
        .filter(|p| p.id == 241)
        .map(|p| {
            let mut u = mc_net::proto2::BandUnload::default();
            u.read(&mut In::new(p.bytes.as_deref().unwrap())).unwrap();
            u
        })
        .filter(|u| (u.chunk_x, u.chunk_z) == col)
        .collect();
    assert_eq!(unloads.len(), 1, "one BandUnload for the demoted column");
    assert_eq!(unloads[0].sections, vec![-1i8, 16]);
    assert!(!s.server.net().players[idx].v2.sent.contains_key(&col), "forgotten after the unload");
}

#[test]
fn a_chunk_leaving_the_view_stays_as_a_far_chunk_and_one_entering_it_is_sent_real() {
    let tmp = Temp::new("move");
    save_world(&tmp.0, 22);
    let mut s = stage(&tmp.0, 10, 10, true);
    let want = cells(s.center, 10);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let mark = sent_len(&mut s);
    // the player walks 6 chunks east
    let eid = s.server.net().players[s.idx].eid;
    s.server.with_net(|net, world| {
        if let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get_mut(&eid) {
            p.base.x += 6.0 * 16.0;
        }
        net.chunk_map_move_player(world, eid);
    });
    let new_center = (s.center.0 + 6, s.center.1);
    let ring_now = cells(new_center, 10);
    let old_real_all: HashSet<(i32, i32)> = (-VIEW..=VIEW).flat_map(|dx| (-VIEW..=VIEW).map(move |dz| (s.center.0 + dx, s.center.1 + dz))).collect();
    let new_cells = ring_now.iter().filter(|c| !want.contains(c) && !old_real_all.contains(c)).count();
    assert!(new_cells > 0);
    assert!(
        tick_until(&mut s, 120, |s| s.server.net().players[s.idx].pending_chunks.is_empty() && s.server.net().far_stats.sent as usize >= want.len() + new_cells),
        "the new part of the ring arrives"
    );
    let after = got(&mut s, mark);
    // chunks that were real and are in the new ring were demoted, not unloaded
    let old_real: HashSet<(i32, i32)> = (-VIEW..=VIEW).flat_map(|dx| (-VIEW..=VIEW).map(move |dz| (s.center.0 + dx, s.center.1 + dz))).collect();
    let demoted: HashSet<(i32, i32)> = after.iter().filter_map(|g| if let Got::Mark(fr::Mark::Demote, k) = g { Some(k.clone()) } else { None }).flatten().collect();
    let unloaded: HashSet<(i32, i32)> = after.iter().filter_map(|g| if let Got::Unload(x, z) = g { Some((*x, *z)) } else { None }).collect();
    let should_demote: HashSet<(i32, i32)> = old_real.iter().copied().filter(|&(x, z)| fr::distance(new_center, x, z) > VIEW && fr::distance(new_center, x, z) <= 10).collect();
    assert!(!should_demote.is_empty());
    assert_eq!(demoted, should_demote, "left the view, still in the ring: demoted");
    assert!(unloaded.is_disjoint(&demoted), "a demoted chunk is not also unloaded");
    // far chunks of the old ring now beyond 10 of the new centre are unloaded; none inside the new ring is
    for &(x, z) in &unloaded {
        assert!(fr::distance(new_center, x, z) > 10, "({x}, {z}) is inside the ring and was unloaded");
    }
    let expected_unload: HashSet<(i32, i32)> = want.iter().copied().filter(|&(x, z)| fr::distance(new_center, x, z) > 10).collect();
    assert_eq!(unloaded, expected_unload);
    // old far chunks that are now in the real view arrive as real chunks (a bulk packet without an Expect marker before it)
    let mut expect: HashSet<(i32, i32)> = HashSet::new();
    let mut real_after: HashSet<(i32, i32)> = HashSet::new();
    for g in &after {
        match g {
            Got::Mark(fr::Mark::Expect, k) => expect.extend(k.iter().copied()),
            Got::Bulk(k) => {
                for c in k {
                    if !expect.remove(c) {
                        real_after.insert(*c);
                    }
                }
            }
            _ => {}
        }
    }
    let should_real: HashSet<(i32, i32)> = (-VIEW..=VIEW).flat_map(|dx| (-VIEW..=VIEW).map(move |dz| (new_center.0 + dx, new_center.1 + dz))).filter(|c| !old_real.contains(c)).collect();
    assert_eq!(real_after, should_real, "the new view comes as real chunks, replacing the far copies");
    // the server's own record agrees: nothing inside the view is a far chunk
    let st_keys: Vec<(i32, i32)> = s.server.net().far_sent_keys(s.idx);
    assert!(st_keys.iter().all(|&(x, z)| fr::distance(new_center, x, z) > VIEW), "no real chunk is recorded as far");
}

#[test]
fn a_smaller_render_distance_unloads_the_chunks_beyond_it() {
    let tmp = Temp::new("shrink");
    save_world(&tmp.0, 14);
    let mut s = stage(&tmp.0, 12, 12, true);
    let want = cells(s.center, 12);
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= want.len()));
    let mark = sent_len(&mut s);
    let t = s.server.net().ticks + 1;
    let msg = {
        let data = fr::encode_distance(7);
        let p = CustomPayload { channel: mc_net::JString::from(fr::CHANNEL), size: data.len() as i32, data: Some(data) };
        let mut o = mc_net::Out::new();
        p.write(&mut o).unwrap();
        let mut b = vec![p.id()];
        b.extend_from_slice(&o.buf);
        b
    };
    s.server.queue_incoming(s.idx, t, msg);
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.unloaded as usize >= want.difference(&cells(s.center, 7)).count()));
    let unloaded: HashSet<(i32, i32)> = got(&mut s, mark).into_iter().filter_map(|g| if let Got::Unload(x, z) = g { Some((x, z)) } else { None }).collect();
    assert_eq!(unloaded, want.difference(&cells(s.center, 7)).copied().collect::<HashSet<_>>());
}

#[test]
fn a_dimension_change_forgets_the_ring_and_drops_late_reads() {
    let tmp = Temp::new("dim");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.sent > 20));
    let before = s.server.net().far_stats.sent;
    // (the client's far chunks belonged to another dimension: a respawn in the same one keeps them, see far_ring_fix_tests)
    s.server.net().players[s.idx].far.dim_seen = 7;
    s.server.net().far_reset(s.idx);
    assert!(s.server.net().far_sent_keys(s.idx).is_empty());
    // reads already in flight for the old world are dropped, not sent
    let mark = sent_len(&mut s);
    s.server.net().players[s.idx].far.client_rd = 0;
    for _ in 0..30 {
        tick(&mut s);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(s.server.net().far_stats.sent, before, "nothing from the old epoch is sent");
    assert!(!got(&mut s, mark).iter().any(|g| matches!(g, Got::Bulk(_))));
}

#[test]
fn a_world_without_a_save_directory_has_no_ring() {
    // an in-memory world (no storage): the ring has nothing to read and must not crash
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let mut server = Server::new(world, VIEW, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().far_max = 12;
    let idx = server.login("mem");
    server.net().players[idx].far.registered = true;
    server.net().players[idx].far.client_rd = 12;
    for _ in 0..60 {
        server.tick();
    }
    assert_eq!(server.net().far_stats.reads, 0);
}

#[test]
fn a_saved_chunk_changed_on_disk_is_sent_again_and_a_demoted_one_is_not_looked_at() {
    let tmp = Temp::new("recheck");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 8, 8, true);
    let want = cells(s.center, 8);
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.sent as usize >= want.len()));
    // the save is written again (a later autosave): the region header says so
    std::thread::sleep(Duration::from_millis(1100));
    let key = (s.center.0 + 5, s.center.1);
    let region = tmp.0.join("region").join(format!("r.{}.{}.mca", key.0 >> 5, key.1 >> 5));
    let mut bytes = std::fs::read(&region).unwrap();
    let slot = ((key.0 & 31) + (key.1 & 31) * 32) as usize;
    let stamp = i32::from_be_bytes(bytes[4096 + slot * 4..4100 + slot * 4].try_into().unwrap()) + 100;
    bytes[4096 + slot * 4..4100 + slot * 4].copy_from_slice(&stamp.to_be_bytes());
    std::fs::write(&region, &bytes).unwrap();
    let mark = sent_len(&mut s);
    let sent_before = s.server.net().far_stats.sent;
    // the look comes every RECHECK_EVERY ticks
    assert!(tick_until(&mut s, 60, |s| s.server.net().far_stats.sent > sent_before));
    let again = far_keys(&got(&mut s, mark));
    assert_eq!(again, HashSet::from([key]), "only the chunk whose save time changed is sent again");
}

#[test]
fn the_pool_reads_a_job_for_a_missing_directory_as_absent() {
    let pool = crate::far_ring::FarPool::new(1);
    drop(pool);
    let mut r = mc_core::far_read::FarReader::new(PathBuf::from("no/such/dir"));
    assert!(matches!(r.read(1, 2, true), mc_core::far_read::FarRead::Absent));
    let _: HashMap<i32, i32> = HashMap::new();
}

/// A live view distance change (single player: Render Distance / Server View) with a far ring: raising it sends the new real chunks and the far ring
/// is made again for the new inner radius (what the ring held inside the new view is replaced by real chunks, the rest stays); lowering it drops the
/// real ring chunks to far chunks (no unload packet for a chunk the ring still wants).
#[test]
fn a_live_view_change_moves_the_edge_between_the_real_chunks_and_the_far_ring() {
    let tmp = Temp::new("live-view");
    save_world(&tmp.0, 12);
    let mut s = stage(&tmp.0, 10, 10, true);
    let (cx, cz) = s.center;
    assert!(tick_until(&mut s, 60, |s| s.server.net().players[s.idx].pending_chunks.is_empty()));
    assert!(tick_until(&mut s, 120, |s| s.server.net().far_stats.sent as usize >= cells(s.center, 10).len()));
    assert_eq!(s.server.net().chunk_map.view_distance, VIEW);
    // raise: view 5
    let from = sent_len(&mut s);
    s.server.set_view_distance(5);
    assert!(tick_until(&mut s, 60, |s| s.server.net().chunk_map.view_distance == 5 && s.server.net().players[s.idx].pending_chunks.is_empty()));
    let raised = got(&mut s, from);
    let real: HashSet<(i32, i32)> = raised.iter().filter_map(|g| if let Got::Bulk(k) = g { Some(k.clone()) } else { None }).flatten().collect();
    assert!(real.contains(&(cx + 5, cz)) && real.contains(&(cx - 4, cz + 5)), "the new real ring was sent");
    assert!(!raised.iter().any(|g| matches!(g, Got::Unload(..))), "nothing the ring wants was unloaded: {raised:?}");
    assert_eq!(s.server.net().chunk_map.holders.len(), 121, "11 x 11 chunks are held now");
    // lower: view 3 again: the chunks that left the real view stay as far chunks
    let from = sent_len(&mut s);
    s.server.set_view_distance(VIEW);
    assert!(tick_until(&mut s, 60, |s| s.server.net().chunk_map.view_distance == VIEW));
    tick_until(&mut s, 2, |_| false);
    let lowered = got(&mut s, from);
    assert!(!lowered.iter().any(|g| matches!(g, Got::Unload(x, z) if fr::distance((cx, cz), *x, *z) <= 10)), "a chunk the ring still wants is kept: {lowered:?}");
    assert!(lowered.iter().any(|g| matches!(g, Got::Mark(fr::Mark::Demote, _))), "the client is told they are far now");
    assert_eq!(s.server.net().chunk_map.holders.len(), 49);
}
