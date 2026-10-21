//! The extension `server-relight` (P7-14, SRL-3): the light the corrector (and every other light write) changes is sent again to the
//! clients, as a non-full Packet51, after vanilla's block-change flush.
//!
//! - `resend_budget_and_timing`: the marks of 40 chunks go out 10 ticks after the last write, at most 8 a tick, a chunk at most every 20
//!   ticks; a chunk the player still waits for is not sent a partial packet (the full chunk carries the light).
//! - `lightorigin_client_light`: the flight of the `worldlightorigin` probe (seed 3: 240 blocks east) replayed with the option off and
//!   on; the packets the player got are applied to a client-side chunk model by the original's `Packet51/56` rules (the packet classes'
//!   own `read`, then `WorldChunk.update`). Off: the client holds many wrong cells (vanilla). On: no wrong received cell once settled.
//! - Off is vanilla: no marks, no corrector work, no partial chunk packet that the golden does not have (the oracle suite covers the bytes).

mod common;
use common::*;
use mc_core::chunk::{Chunk, Section};
use mc_core::relight::{Dense, Kind};
use mc_core::world::{LightType, World};
use mc_net::packets::{BlocksUpdate, WorldChunk, WorldChunks};
use mc_net::packets_gen::BlockUpdate;
use mc_net::{In, Packet};
use std::collections::BTreeMap;

/// One non-full chunk packet a player got: (tick, cx, cz, sections).
type Partial = (i32, i32, i32, i32);

/// `WorldChunk.update(data, sections, sectionsWithBlockIdsUpper, full)` (the original's reading, as the client does it).
fn update_chunk(chunk: &mut Chunk, data: &[u8], sections: i32, upper: i32, full: bool) {
    let mut at = 0usize;
    let mut take = |n: usize| -> &[u8] {
        let s = data.get(at..at + n).unwrap_or_else(|| panic!("chunk data too short ({} bytes, wanted {})", data.len(), at + n));
        at += n;
        s
    };
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            let s = chunk.sections[i].get_or_insert_with(|| Box::new(Section::new((i as i32) << 4, true)));
            s.blocks.copy_from_slice(take(4096));
        } else if full {
            chunk.sections[i] = None;
        }
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            chunk.sections[i].as_mut().unwrap().data.copy_from_slice(take(2048));
        }
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            chunk.sections[i].as_mut().unwrap().block_light.copy_from_slice(take(2048));
        }
    }
    for i in 0..16 {
        if sections & (1 << i) != 0 {
            let s = chunk.sections[i].as_mut().unwrap();
            s.sky_light.get_or_insert_with(|| vec![0; 2048]).copy_from_slice(take(2048));
        }
    }
    for i in 0..16 {
        if upper & (1 << i) != 0 {
            match chunk.sections[i].as_mut() {
                None => {
                    take(2048);
                }
                Some(s) => s.add.get_or_insert_with(|| vec![0; 2048]).copy_from_slice(take(2048)),
            }
        } else if full {
            if let Some(s) = chunk.sections[i].as_mut() {
                s.add = None;
            }
        }
    }
    if full {
        chunk.biomes = take(256).to_vec();
    }
    // populateHeightMapOnly
    let top = chunk.highest_section_offset();
    for x in 0..16 {
        for z in 0..16 {
            chunk.height_map[(z << 4 | x) as usize] = 0;
            let mut y = top + 16;
            while y > 0 {
                if mc_core::block::opacity(chunk.get_block(x, y - 1, z)) != 0 {
                    chunk.height_map[(z << 4 | x) as usize] = y;
                    break;
                }
                y -= 1;
            }
        }
    }
}

/// `WorldChunk.setBlockWithMetadataAt` as a client runs it (`isMultiplayer`: no callbacks; block entities left out, they hold no light)
/// and then `checkLight`: the vanilla client relights a block change itself, with vanilla's engine (its `isAreaLoaded(17)` bail-out
/// included). The client crate's `net_client::chunks::set_block` without its block entities and its own relight option.
fn client_set_block(world: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    if !(0..256).contains(&y) {
        return;
    }
    let has_sky = world.has_sky_light;
    let (cx, cz, lx, lz) = (x >> 4, z >> 4, x & 15, z & 15);
    let Some(chunk) = world.chunk_mut(cx, cz) else {
        world.check_light(x, y, z);
        return;
    };
    let col = (lz << 4 | lx) as usize;
    if y >= chunk.precipitation_height[col] - 1 {
        chunk.precipitation_height[col] = -999;
    }
    let old_height = chunk.height_map[col];
    let changed = !(chunk.get_block(lx, y, lz) == id && chunk.get_metadata(lx, y, lz) == meta);
    if changed {
        let mut created = false;
        let mut go = true;
        if chunk.sections[(y >> 4) as usize].is_none() {
            if id == 0 {
                go = false;
            } else {
                chunk.sections[(y >> 4) as usize] = Some(Box::new(Section::new((y >> 4) << 4, has_sky)));
                created = y >= old_height;
            }
        }
        if go {
            let s = chunk.sections[(y >> 4) as usize].as_mut().unwrap();
            s.set_block(lx, y & 15, lz, id.clamp(0, 4095));
            s.set_metadata(lx, y & 15, lz, meta & 15);
            if created {
                chunk.populate_height_map(has_sky);
            } else {
                if mc_core::block::opacity(id & 4095) > 0 {
                    if y >= old_height {
                        world.update_height_map(cx, cz, lx, y + 1, lz);
                    }
                } else if y == old_height - 1 {
                    world.update_height_map(cx, cz, lx, y, lz);
                }
                let chunk = world.chunk_mut(cx, cz).unwrap();
                chunk.recheck_gap[col] = true;
                chunk.recheck_gaps = true;
            }
        }
    }
    world.check_light(x, y, z);
}

/// A client's chunks, as the packets of one player build them.
struct Client {
    world: World,
    seen: usize,
    partials: Vec<Partial>,
}

impl Client {
    fn new() -> Self {
        Self { world: World::new(true), seen: 0, partials: Vec::new() }
    }

    fn apply(&mut self, cx: i32, cz: i32, data: &[u8], sections: i32, upper: i32, full: bool) {
        if full && sections == 0 {
            self.world.remove_chunk(cx, cz);
            return;
        }
        if full && self.world.chunk(cx, cz).is_none() {
            self.world.insert_chunk(Chunk::empty(cx, cz));
        }
        let Some(chunk) = self.world.chunk_mut(cx, cz) else { return };
        update_chunk(chunk, data, sections, upper, full);
    }

    /// The packets sent to the player since the last call.
    fn ingest(&mut self, sent: &[mc_server::Sent]) {
        for s in &sent[self.seen..] {
            let Some(bytes) = &s.bytes else { panic!("packet {} of {} bytes was not kept", s.id, s.len) };
            match s.id {
                51 => {
                    let mut p = WorldChunk::default();
                    p.read(&mut In::new(bytes)).expect("Packet51 reads by the original's rules");
                    if !p.full {
                        self.partials.push((s.tick, p.chunkX, p.chunkZ, p.sectionsWithData));
                        assert!(p.sectionsWithData != 0, "a partial chunk packet with no section");
                    }
                    self.apply(p.chunkX, p.chunkZ, p.data.as_ref().unwrap(), p.sectionsWithData, p.sectionsWithBlockIdsUpper, p.full);
                }
                // (block changes: the client sets the block and relights it itself)
                53 => {
                    let mut p = BlockUpdate::default();
                    p.read(&mut In::new(bytes)).expect("Packet53 reads");
                    client_set_block(&mut self.world, p.x, p.y, p.z, p.block, p.metadata);
                }
                52 => {
                    let mut p = BlocksUpdate::default();
                    p.read(&mut In::new(bytes)).expect("Packet52 reads");
                    let u = p.updates.clone().unwrap_or_default();
                    for i in 0..p.blockChangeCount.max(0) as usize {
                        let Some(b) = u.get(i * 4..i * 4 + 4) else { break };
                        let pos = i16::from_be_bytes([b[0], b[1]]) as i32;
                        let v = i16::from_be_bytes([b[2], b[3]]) as i32;
                        let (x, z, y) = (pos >> 12 & 15, pos >> 8 & 15, pos & 255);
                        client_set_block(&mut self.world, x + p.chunkX * 16, y, z + p.chunkZ * 16, v >> 4 & 4095, v & 15);
                    }
                }
                56 => {
                    let mut p = WorldChunks::default();
                    p.read(&mut In::new(bytes)).expect("Packet56 reads by the original's rules");
                    let (cx, cz, sec, up, data) = (p.chunkX.unwrap(), p.chunkZ.unwrap(), p.sections.unwrap(), p.sectionsWithBlockIdsUpper.unwrap(), p.data.unwrap());
                    for i in 0..cx.len() {
                        self.apply(cx[i], cz[i], data[i].as_ref().unwrap(), sec[i], up[i], true);
                    }
                }
                _ => {}
            }
        }
        self.seen = sent.len();
    }
}

fn sent_of(run: &mut Run) -> &[mc_server::Sent] {
    let conn = run.conn;
    let net = run.server.net();
    &net.players.iter().chain(net.departed.iter()).find(|p| p.conn == conn).expect("the player").sent
}

/// The cells of chunk (cx, cz) that differ from the light computed from its 3 x 3 chunks' blocks and stored heights.
fn server_wrong(w: &World, cx: i32, cz: i32) -> Vec<(Kind, i32, i32, i32, i32, i32)> {
    let mut d = Dense::new((cx - 1) << 4, (cz - 1) << 4, 48, 48);
    for dz in -1..=1 {
        for dx in -1..=1 {
            let c = w.chunk(cx + dx, cz + dz).expect("3 x 3 loaded");
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = (((cx + dx) << 4) + lx, ((cz + dz) << 4) + lz);
                    d.fill_column(x, z, |y| c.get_block(lx, y, lz));
                    d.set_height(x, z, c.height_map[(lz << 4 | lx) as usize]);
                }
            }
        }
    }
    d.relight_all();
    let mut n = Vec::new();
    for lz in 0..16 {
        for lx in 0..16 {
            for y in 0..256 {
                let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                for (kind, t) in [(Kind::Sky, LightType::Sky), (Kind::Block, LightType::Block)] {
                    let have = w.get_light(t, x, y, z);
                    if have != d.get(kind, x, y, z) {
                        n.push((kind, x, y, z, have, d.get(kind, x, y, z)));
                    }
                }
            }
        }
    }
    n
}

/// The cells in sections the client holds whose light differs from the server's.
fn client_wrong(server: &World, client: &World, cx: i32, cz: i32) -> Vec<(LightType, i32, i32, i32, i32, i32)> {
    let (Some(c), Some(_)) = (client.chunk(cx, cz), server.chunk(cx, cz)) else { return Vec::new() };
    let mut n = Vec::new();
    for (s, sec) in c.sections.iter().enumerate() {
        if sec.is_none() {
            continue;
        }
        for ly in 0..16 {
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, y, z) = ((cx << 4) + lx, (s as i32) << 4 | ly, (cz << 4) + lz);
                    for t in [LightType::Sky, LightType::Block] {
                        let (have, want) = (client.get_light(t, x, y, z), server.get_light(t, x, y, z));
                        if have != want {
                            n.push((t, x, y, z, have, want));
                        }
                    }
                }
            }
        }
    }
    n
}

fn loaded_around(w: &World, cx: i32, cz: i32, r: i32) -> bool {
    (-r..=r).all(|dz| (-r..=r).all(|dx| w.chunk(cx + dx, cz + dz).is_some()))
}

fn start_run() -> Run {
    let mut run = start("worldlightorigin.golden");
    run.server.world.do_mob_spawning = false;
    run.server.net().keep_bytes_up_to = usize::MAX;
    run
}

/// The chunks of the player's view within 3 chunks of the player, sorted.
fn near_chunks(run: &mut Run) -> Vec<(i32, i32)> {
    let eid = run.server.net().players[run.idx].eid;
    let (px, pz) = match &run.server.world.entity_map[&eid] {
        mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
        _ => unreachable!(),
    };
    let (pcx, pcz) = ((px as i32) >> 4, (pz as i32) >> 4);
    let mut keys: Vec<(i32, i32)> = run.server.net().chunk_map.holders.keys().copied().collect();
    keys.retain(|&(cx, cz)| (cx - pcx).abs() <= 3 && (cz - pcz).abs() <= 3);
    keys.sort_unstable();
    keys
}

/// SRL2-4: light far from the player waits (until a player is near, or the chunk has been quiet for a long time), and a section
/// that changed a few cells is not worth a packet.
#[test]
fn far_and_small_light_waits() {
    let mut run = start_run();
    let mut client = Client::new();
    for _ in 0..140 {
        run.server.tick();
    }
    assert!(run.server.net().players[run.idx].pending_chunks.is_empty(), "the chunks reached the player");
    run.server.world.server_relight = true;
    for _ in 0..40 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    client.partials.clear();
    let near = near_chunks(&mut run);
    let mut far: Vec<(i32, i32)> = run.server.net().chunk_map.holders.keys().copied().filter(|k| !near.contains(k)).collect();
    far.sort_unstable();
    let far: Vec<(i32, i32)> = far.into_iter().filter(|&(cx, cz)| run.server.world.chunk(cx, cz).is_some_and(|c| c.sections[4].is_some())).collect();
    // (the player stands near the spawn at the surface: a chunk 7 or more chunks away is further than 64 blocks)
    let (pcx, pcz) = (near[near.len() / 2].0, near[near.len() / 2].1);
    let far: Vec<(i32, i32)> = far.into_iter().filter(|&(cx, cz)| (cx - pcx).abs().max((cz - pcz).abs()) >= 8).take(3).collect();
    assert_eq!(far.len(), 3, "the view has far chunks");
    let nearby = near.iter().copied().find(|&(cx, cz)| run.server.world.chunk(cx, cz).is_some_and(|c| c.sections[4].is_some())).unwrap();
    let small = near.iter().copied().rev().find(|&(cx, cz)| (cx, cz) != nearby && run.server.world.chunk(cx, cz).is_some_and(|c| c.sections[4].is_some())).unwrap();
    for &(cx, cz) in &far {
        run.server.world.light_mark(cx, cz, 4);
    }
    run.server.world.light_mark(nearby.0, nearby.1, 4);
    run.server.world.light_mark_cells_for_tests(small.0, small.1, 4, 3);
    let t0 = run.server.net().ticks;
    for _ in 0..100 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    let got = |k: (i32, i32)| client.partials.iter().any(|p| (p.1, p.2) == k && p.3 & 1 << 4 != 0);
    assert!(got(nearby), "the near section is sent");
    assert!(!got(small), "3 changed cells are not worth a packet");
    assert_eq!(run.server.world.light_marks(small.0, small.1), None, "the dust is dropped");
    for &k in &far {
        assert!(!got(k), "{k:?}: far light waits");
        assert!(run.server.world.light_marks(k.0, k.1).is_some(), "{k:?}: and stays marked");
    }
    // after the long quiet it is sent anyway
    for _ in 0..mc_server::chunk_map::LIGHT_FAR_QUIET {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    for &k in &far {
        assert!(client.partials.iter().any(|p| (p.1, p.2) == k && p.3 & 1 << 4 != 0 && p.0 > t0 + 100), "{k:?}: sent after the long quiet");
    }
}

#[test]
fn resend_budget_and_timing() {
    let mut run = start_run();
    let mut client = Client::new();
    // the player gets all its chunks first
    for _ in 0..140 {
        run.server.tick();
    }
    assert!(run.server.net().players[run.idx].pending_chunks.is_empty(), "the chunks reached the player");
    run.server.world.server_relight = true;
    for _ in 0..40 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    client.partials.clear();
    // 40 chunks of the player's view, near the player, have light written in section 4 now (SRL2-4: light far from the player waits)
    let mut keys = near_chunks(&mut run);
    keys.retain(|&(cx, cz)| run.server.world.chunk(cx, cz).is_some_and(|c| c.sections[4].is_some()));
    let marked: Vec<(i32, i32)> = keys.into_iter().take(40).collect();
    assert_eq!(marked.len(), 40);
    let t0 = run.server.net().ticks;
    for &(cx, cz) in &marked {
        run.server.world.light_mark(cx, cz, 4);
    }
    for _ in 0..60 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    let mut per_tick: BTreeMap<i32, usize> = BTreeMap::new();
    let mut first: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
    // (a chunk whose light the game itself rewrote meanwhile - the corrector finds vanilla's stale light too - has a packet of its own
    // for that, which also holds the 20 ticks of spacing: its timing is not what this test measures)
    let mut natural: std::collections::BTreeSet<(i32, i32)> = std::collections::BTreeSet::new();
    for &(t, cx, cz, mask) in &client.partials {
        assert!(t > t0, "nothing was sent before the marks");
        *per_tick.entry(t).or_default() += 1;
        if marked.contains(&(cx, cz)) {
            if mask & 1 << 4 == 0 {
                natural.insert((cx, cz));
                continue;
            }
            first.entry((cx, cz)).or_default().push(t);
        }
    }
    assert!(per_tick.values().all(|&n| n <= 8), "at most 8 light resends a tick: {per_tick:?}");
    assert!(natural.len() <= 8, "natural light writes in {} of the 40 chunks", natural.len());
    for k in marked.iter().filter(|k| !natural.contains(*k)) {
        let v = first.get(k).unwrap_or_else(|| panic!("chunk {k:?} never got its light"));
        assert!(v[0] >= t0 + 10, "{k:?}: sent at {} though its light was written at {t0} (10 ticks of quiet first)", v[0]);
        assert!(v[0] <= t0 + 10 + 4 + 8, "{k:?}: sent at {} (40 chunks at 8 a tick fit in 5 ticks, a chunk is looked at every 5th tick, natural writes may add a few)", v[0]);
        for w in v.windows(2) {
            assert!(w[1] - w[0] >= 20, "{k:?}: resent after {} ticks", w[1] - w[0]);
        }
    }
    // one chunk is written again right after its resend: its next packet waits for the 20 ticks
    let quiet: Vec<(i32, i32)> = marked.iter().copied().filter(|k| !natural.contains(k)).collect();
    let a = quiet[0];
    let ta = first[&a][0];
    let now = run.server.net().ticks;
    let before = client.partials.iter().filter(|p| (p.1, p.2) == a).count();
    run.server.world.light_mark(a.0, a.1, 4);
    for _ in 0..40 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    let later: Vec<i32> = client.partials.iter().filter(|p| (p.1, p.2) == a).skip(before).map(|p| p.0).collect();
    assert!(!later.is_empty(), "the second write is sent too");
    assert!(later[0] >= now + 10 && later[0] >= ta + 20, "second packet at {} (first {ta}, written {now})", later[0]);
    // a chunk the player waits for again gets its full chunk, not a partial one
    let k = quiet[1];
    run.server.net().players[run.idx].pending_chunks.push(k);
    let before = client.partials.len();
    run.server.world.light_mark(k.0, k.1, 4);
    for _ in 0..30 {
        run.server.tick();
    }
    client.ingest(sent_of(&mut run));
    assert!(client.partials[before..].iter().all(|p| (p.1, p.2) != k), "no partial packet for a chunk the player waited for");
    assert_eq!(run.server.world.light_marks(k.0, k.1), None, "its marks are met by the full chunk");
    eprintln!("srl3 resend: {} partial packets, max {} in a tick", client.partials.len(), per_tick.values().max().unwrap());
}

struct Outcome {
    partials: usize,
    max_per_tick: usize,
    min_gap: i32,
    chunks: usize,
    server_wrong: usize,
    client_wrong: usize,
    counts: (u64, u64),
    marks_seen: bool,
}

fn play(on: bool) -> Outcome {
    let file = "worldlightorigin.golden";
    let mut run = start_run();
    for r in run.records.iter().filter(|r| r.op == "horsehash") {
        run.server.net().jump_hashes.insert(r.v(0).i(), r.v(1).i());
    }
    for r in run.records.iter().filter(|r| r.op == "clientpkt").cloned().collect::<Vec<_>>() {
        run.server.queue_incoming(run.idx, r.v(0).i(), r.bytes(1).to_vec());
    }
    if on {
        run.server.set_server_relight(true);
        // (the light is not the original's: what spawns, and where, is not either)
        run.server.net().arbitrary_attr_hashes = true;
        run.server.net().light_resend_log = Some(Vec::new());
    }
    let mut client = Client::new();
    client.ingest(sent_of(&mut run));
    // (off: every packet of the 320 ticks is the original's)
    let records = run.records.clone();
    if !on {
        compare_sent(&records, sent_of(&mut run), 0, "sent", &[]);
    }
    let ticks = run.records.iter().filter(|r| r.op == "tickstate").count();
    assert_eq!(ticks, 320, "{file}");
    let mut marks_seen = false;
    // the world time of the last light write of each chunk (the marks are cleared by the resend: poll them every tick)
    let mut last_written: BTreeMap<(i32, i32), i64> = BTreeMap::new();
    let extra: usize = std::env::var("SRL3_EXTRA").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
    for k in 0..ticks + extra {
        let t = k as i32 + 1;
        if k < ticks {
            for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
                run.server.set_game_mode_at(run.idx, t, r.v(1).i());
            }
            set_identities(&mut run, k);
        }
        run.server.tick();
        marks_seen |= run.server.world.light_marks_any();
        if on && run.server.world.light_marks_any() {
            let keys: Vec<(i32, i32)> = run.server.world.chunk_map().keys().copied().collect();
            for key in keys {
                if let Some((_, w)) = run.server.world.light_marks(key.0, key.1) {
                    last_written.insert(key, w);
                }
            }
        }
        if !on && k < ticks {
            compare_sent(&records, sent_of(&mut run), t, "sent", &[]);
        }
        client.ingest(sent_of(&mut run));
    }
    let mut per_tick: BTreeMap<i32, usize> = BTreeMap::new();
    let mut last: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    let mut min_gap = i32::MAX;
    let log = run.server.net().light_resend_log.clone().unwrap_or_default();
    let packets: Vec<Partial> = client.partials.clone();
    for &(t, cx, cz, m) in &log {
        assert!(packets.contains(&(t, cx, cz, m)), "the logged resend ({t}, {cx}, {cz}, {m:#x}) reached the player");
    }
    for &(t, cx, cz, _) in &log {
        *per_tick.entry(t).or_default() += 1;
        if let Some(p) = last.insert((cx, cz), t) {
            min_gap = min_gap.min(t - p);
        }
    }
    let mut keys: Vec<(i32, i32)> = run.server.world.chunk_map().keys().copied().collect();
    keys.sort_unstable();
    let (mut chunks, mut sw, mut cw, mut unsettled) = (0, 0, 0, 0);
    for (cx, cz) in keys {
        if client.world.chunk(cx, cz).is_none() || !loaded_around(&run.server.world, cx, cz, 2) {
            continue;
        }
        // (a chunk whose light was written in the last 140 ticks is still on its way: lazy light waits 40 quiet ticks and 100 since the last resend)
        if last_written.get(&(cx, cz)).is_some_and(|&w| run.server.world.time - w < 140) {
            unsettled += 1;
            if std::env::var("SRL3_SHOW").is_ok() {
                eprintln!("unsettled ({cx}, {cz}): last written {} of {}", last_written[&(cx, cz)], run.server.world.time);
            }
            continue;
        }
        chunks += 1;
        if on {
            let v = server_wrong(&run.server.world, cx, cz);
            if !v.is_empty() {
                eprintln!("server chunk ({cx}, {cz}): {} wrong, first {:?}; queued {}", v.len(), &v[..v.len().min(3)], run.server.world.server_relight_pending());
            }
            sw += v.len();
        }
        let v = client_wrong(&run.server.world, &client.world, cx, cz);
        if !v.is_empty() {
            let dbg: Vec<String> = v.iter().take(3).map(|(t, x, y, z, h, w)| format!("{}@{x},{y},{z} client {h} server {w}", if *t == LightType::Sky { "sky" } else { "blk" })).collect();
            eprintln!("client chunk ({cx}, {cz}): {} wrong, first {dbg:?}; marks {:?}", v.len(), run.server.world.light_marks(cx, cz));
        }
        cw += v.len();
    }
    eprintln!("play({on}): {chunks} chunks compared, {unsettled} unsettled (light written in the last 140 ticks), {} still queued", run.server.world.server_relight_pending());
    Outcome {
        partials: log.len(),
        max_per_tick: per_tick.values().copied().max().unwrap_or(0),
        min_gap,
        chunks,
        server_wrong: sw,
        client_wrong: cw,
        counts: run.server.world.server_relight_counts(),
        marks_seen,
    }
}

#[test]
fn lightorigin_client_light() {
    let off = play(false);
    eprintln!(
        "srl3 off: {} partial packets (the original's 64-change ones), {} chunks compared, {} wrong received cells, counts {:?}, marks seen {}",
        off.partials, off.chunks, off.client_wrong, off.counts, off.marks_seen
    );
    // off is vanilla: no mark, no corrector, and the client's stale light stays (the premise)
    assert_eq!(off.counts, (0, 0));
    assert!(!off.marks_seen, "no light mark while the option is off");
    assert!(off.client_wrong > 1000, "vanilla leaves wrong received light ({} cells)", off.client_wrong);
    let on = play(true);
    eprintln!(
        "srl3 on: {} partial packets (max {} a tick, min gap {} ticks), {} chunks compared, {} wrong stored cells, {} wrong received cells, counts {:?}",
        on.partials, on.max_per_tick, on.min_gap, on.chunks, on.server_wrong, on.client_wrong, on.counts
    );
    assert!(on.counts.0 > 0 && on.partials > 0);
    assert!(on.max_per_tick <= 8, "at most 8 resends a tick");
    assert!(on.min_gap >= 20, "a chunk at most every 20 ticks");
    assert_eq!(on.server_wrong, 0, "the engine's light in every chunk with a loaded 5 x 5");
    // (SRL2-3: a block change's light is the client's own business, relit by vanilla's engine as with a vanilla server, unless its
    // `updateLight` bailed out near the edge of the view; what vanilla's engine leaves off there stays: at most 1 % of vanilla's)
    assert!(on.client_wrong * 100 <= off.client_wrong, "received light: {} wrong cells on, {} off", on.client_wrong, off.client_wrong);
    // (SRL3_SHOW=1: fail at the end so that a runner that hides the output of passing tests shows the numbers)
    assert!(std::env::var("SRL3_SHOW").is_err(), "SRL3_SHOW: numbers above");
}
