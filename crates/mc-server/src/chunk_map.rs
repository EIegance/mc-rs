//! `ChunkMap` and its `ChunkHolder`s: which players see which chunks, the block changes sent to them.

use crate::data;
use crate::{Net, ServerHooks};
use mc_core::world::World;

/// `ChunkMap.ChunkHolder`.
#[derive(Debug)]
pub struct Holder {
    /// The players (entity ids) in the order they were added.
    pub players: Vec<u64>,
    pub pos: (i32, i32),
    dirty_blocks: [i16; 64],
    blocks_changed: usize,
    dirty_sections: i32,
    last_update_time: i64,
    /// The extension `server-relight`: the world time of the last light resend to this holder's players.
    last_light_resend: i64,
    /// The holder's place in creation order (`ChunkMap::chunks` is sorted by it): the light resend pass finds where a marked chunk stands in
    /// the round without walking the list.
    seq: u64,
    /// WG-D5: the changed rows outside the core band (their y does not fit the 8 bits of `dirty_blocks`): (local x << 4 | local z, y).
    band_changes: Vec<(u8, i32)>,
    /// More than 63 band rows changed: the sections are sent whole.
    band_overflow: bool,
    /// Bit `sy + 8` for each band section with a change.
    band_dirty: u64,
}

impl Holder {
    /// Nothing changed since the last flush (the holder is not in the chunk map's dirty list).
    fn clean(&self) -> bool {
        self.blocks_changed == 0 && self.band_changes.is_empty() && !self.band_overflow
    }
}

/// `ChunkMap`. Holders are identified by their chunk position (at most one holder per position exists at a time; a
/// holder leaves the `dirty` list when it is removed).
#[derive(Debug)]
pub struct ChunkMap {
    pub players: Vec<u64>,
    pub holders: mc_core::pos_hash::ChunkMap<Holder>,
    /// `chunks`: the holders in creation order.
    chunks: Vec<(i32, i32)>,
    dirty: Vec<(i32, i32)>,
    pub view_distance: i32,
    last_update_time: i64,
    /// The extension `server-relight`: where the light resend pass goes on (an index into `chunks`).
    light_cursor: usize,
    /// The `seq` of the next holder.
    next_seq: u64,
}

/// The extension `server-relight` (SRL-3): a chunk's light must be quiet this many ticks before it is resent.
pub const LIGHT_SETTLE_TICKS: i64 = 10;
/// The extension `server-relight`: a holder gets its light resent at most this often.
pub const LIGHT_RESEND_INTERVAL: i64 = 20;
/// The extension `server-relight` (SRL2-3): lazy light (a block change that moved a height) waits until the chunk has been quiet this
/// long, and its holder got no light resend for [`LIGHT_LAZY_INTERVAL`] ticks.
pub const LIGHT_LAZY_SETTLE_TICKS: i64 = 40;
pub const LIGHT_LAZY_INTERVAL: i64 = 100;
/// The extension `server-relight` (SRL2-4): a section whose light changed fewer cells than this since the clients got it is not resent.
pub const LIGHT_MIN_CELLS: u16 = 6;

/// The extension `server-relight` (SRL2-4): a section's light is resent at once only when a receiver is within this many blocks of it.
pub const LIGHT_NEAR_BLOCKS: u16 = 64;
/// The extension `server-relight` (SRL2-4): a section no receiver is near is resent after the chunk has been quiet this many ticks.
pub const LIGHT_FAR_QUIET: i64 = 300;

/// The extension `server-relight`: light resends per tick and dimension.
pub const LIGHT_RESENDS_PER_TICK: usize = 8;

const ADJACENT: [[i32; 2]; 4] = [[1, 0], [0, 1], [-1, 0], [0, -1]];

impl ChunkMap {
    pub fn new(view_distance: i32) -> Self {
        // (vanilla: 15; here up to 80, which the callers limit: `settings::clamp_view_distance`)
        assert!(view_distance <= crate::settings::MAX_VIEW_DISTANCE, "Too big view radius!");
        assert!(view_distance >= 3, "Too small view radius!");
        Self { players: Vec::new(), holders: Default::default(), chunks: Vec::new(), dirty: Vec::new(), view_distance, last_update_time: 0, light_cursor: 0, next_seq: 0 }
    }

    /// A new holder for the chunk (last in creation order).
    fn add_holder(&mut self, key: (i32, i32)) {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.holders.insert(
            key,
            Holder {
                players: Vec::new(),
                pos: key,
                dirty_blocks: [0; 64],
                blocks_changed: 0,
                dirty_sections: 0,
                last_update_time: 0,
                last_light_resend: i64::MIN / 2,
                seq,
                band_changes: Vec::new(),
                band_overflow: false,
                band_dirty: 0,
            },
        );
        self.chunks.push(key);
    }

    /// Sorts `(chunk, seq)` pairs of held chunks into the order a walk of `chunks` from the index `start` (wrapping round) meets them: the
    /// chunk at `start` and those after it, then those before it. `chunks` is in creation order, which `seq` follows.
    fn sort_round(&self, marked: &mut [((i32, i32), u64)], start: usize) {
        let start_seq = self.holders[&self.chunks[start]].seq;
        marked.sort_unstable_by_key(|&(_, seq)| (seq < start_seq, seq));
    }

    /// The index in `chunks` of the holder with this `seq`.
    fn index_of(&self, seq: u64) -> usize {
        self.chunks.partition_point(|c| self.holders[c].seq < seq)
    }

    /// `ChunkMap.onBlockChanged(x, y, z)`.
    pub fn on_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let key = (x >> 4, z >> 4);
        let Some(h) = self.holders.get_mut(&key) else { return };
        let (lx, lz) = (x & 15, z & 15);
        if !(0..256).contains(&y) {
            // WG-D5: a band row has its own list (the vanilla one packs y into 8 bits)
            if h.clean() {
                self.dirty.push(key);
            }
            h.band_dirty |= 1 << ((y >> 4) + 8);
            let v = (lx << 4 | lz) as u8;
            if h.band_changes.len() >= 64 {
                h.band_overflow = true;
            } else if !h.band_changes.contains(&(v, y)) {
                h.band_changes.push((v, y));
                h.band_overflow = h.band_changes.len() >= 64;
            }
            return;
        }
        if h.clean() {
            self.dirty.push(key);
        }
        h.dirty_sections |= 1 << (y >> 4);
        if h.blocks_changed < 64 {
            let v = (lx << 12 | lz << 8 | y) as i16;
            for i in 0..h.blocks_changed {
                if h.dirty_blocks[i] == v {
                    return;
                }
            }
            h.dirty_blocks[h.blocks_changed] = v;
            h.blocks_changed += 1;
        }
    }
}

impl Net {
    /// Applies the world's logged block changes to the holders (the order and the holders' existence are what
    /// vanilla's immediate `notifyBlockChanged` calls saw: call before any operation that adds or removes holders).
    pub(crate) fn drain_changes(&mut self, world: &mut World) {
        for (x, y, z) in std::mem::take(&mut world.changed_blocks) {
            self.chunk_map.on_block_changed(x, y, z);
        }
    }

    /// `ChunkMap.getChunk(x, z, add)`: a new holder loads its chunk through the chunk cache.
    fn get_holder(&mut self, world: &mut World, x: i32, z: i32, add: bool) -> bool {
        let key = (x, z);
        if self.chunk_map.holders.contains_key(&key) {
            return true;
        }
        if !add {
            return false;
        }
        world.load_chunk(x, z);
        self.chunk_map.add_holder(key);
        true
    }

    /// `ChunkHolder.addPlayer`.
    fn holder_add_player(&mut self, world: &World, key: (i32, i32), eid: u64) {
        let h = self.chunk_map.holders.get_mut(&key).unwrap();
        assert!(!h.players.contains(&eid), "Failed to add player. already is in chunk");
        if h.players.is_empty() {
            h.last_update_time = world.time;
        }
        h.players.push(eid);
        let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
        self.players[idx].pending_chunks.push(key);
    }

    /// `ChunkHolder.removePlayer`: the client is told to drop the chunk; an empty holder goes away (and its chunk is
    /// queued for unloading by the chunk cache).
    fn holder_remove_player(&mut self, world: &mut World, key: (i32, i32), eid: u64) {
        let Some(h) = self.chunk_map.holders.get(&key) else { return };
        if !h.players.contains(&eid) {
            return;
        }
        let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
        let tick = self.ticks;
        // (SRV-RD: a chunk that stays inside the player's far ring is kept by the client as a far chunk)
        let pending = self.players[idx].pending_chunks.contains(&key);
        let kept = self.far_keeps_left_chunk(idx, key, pending);
        if !kept {
            let pkt = data::chunk_packet(world, key.0, key.1, true, 0);
            self.send(idx, tick, &pkt);
        }
        let h = self.chunk_map.holders.get_mut(&key).unwrap();
        h.players.retain(|&p| p != eid);
        if let Some(i) = self.players[idx].pending_chunks.iter().position(|&c| c == key) {
            self.players[idx].pending_chunks.remove(i);
        }
        // (the client drops the whole chunk with the packet above, band sections included; a chunk the far ring keeps loses its bands by BandUnload)
        if kept {
            self.proto2_unload_column(idx, key);
        } else {
            self.proto2_forget_column(idx, key);
        }
        if self.chunk_map.holders[&key].players.is_empty() {
            self.update_inhabited_time(world, key);
            let h = self.chunk_map.holders.remove(&key).unwrap();
            if let Some(i) = self.chunk_map.chunks.iter().position(|&c| c == key) {
                self.chunk_map.chunks.remove(i);
            }
            if !h.clean() {
                if let Some(i) = self.chunk_map.dirty.iter().position(|&c| c == key) {
                    self.chunk_map.dirty.remove(i);
                }
            }
            // chunkCache.unloadChunk: queued (the cache unloads chunks outside the spawn area on later ticks)
            world.queue_chunk_unload(key.0, key.1);
        }
    }

    /// `ChunkHolder.updateInhabitedTime(chunk)`.
    fn update_inhabited_time(&mut self, world: &mut World, key: (i32, i32)) {
        let now = world.time;
        let h = self.chunk_map.holders.get_mut(&key).unwrap();
        let add = now - h.last_update_time;
        h.last_update_time = now;
        let c = world.chunk_mut(key.0, key.1).expect("a held chunk is loaded");
        c.inhabited_time += add;
    }

    /// `ChunkHolder.sendPacket`: to the holder's players that have the chunk (it is not pending for them).
    fn holder_send(&mut self, key: (i32, i32), tick: i32, packet: &dyn mc_net::Packet) {
        let players = self.chunk_map.holders[&key].players.clone();
        for eid in players {
            let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
            if !self.players[idx].pending_chunks.contains(&key) {
                self.send(idx, tick, packet);
            }
        }
    }

    /// `ChunkHolder.sendChanges`.
    fn holder_send_changes(&mut self, world: &mut World, key: (i32, i32)) {
        let tick = self.ticks;
        let (n, dirty, sections, blocks) = {
            let h = &self.chunk_map.holders[&key];
            (h.blocks_changed, h.dirty_sections, h.dirty_sections, h.dirty_blocks)
        };
        let _ = dirty;
        if n != 0 {
            if n == 1 {
                let x = key.0 * 16 + ((blocks[0] >> 12) as i32 & 15);
                let y = blocks[0] as i32 & 255;
                let z = key.1 * 16 + ((blocks[0] >> 8) as i32 & 15);
                let pkt = data::block_update(world, x, y, z);
                self.holder_send(key, tick, &pkt);
                self.send_block_entity_update(world, key, tick, x, y, z);
            } else if n == 64 {
                let (x0, z0) = (key.0 * 16, key.1 * 16);
                // (the extension `server-relight`, SRL2-3: the out-of-band light marks of sections that exist ride along)
                let packet_sections = if world.server_relight {
                    // (SRL2-4: only the light worth a resend and near a receiver rides along)
                    let mut oob = world.light_marks_split(key.0, key.1).map_or(0, |m| m.0);
                    oob &= !world.light_marks_dust(key.0, key.1, oob, LIGHT_MIN_CELLS);
                    if oob != 0 {
                        let receivers: Vec<u64> = self.chunk_map.holders[&key]
                            .players
                            .iter()
                            .copied()
                            .filter(|&eid| !self.players.iter().any(|p| p.eid == eid && p.pending_chunks.contains(&key)))
                            .collect();
                        oob &= self.light_near_sections(world, key, &receivers);
                    }
                    let chunk = world.chunk(key.0, key.1).expect("a held chunk is loaded");
                    sections | (oob & (0..16).filter(|&s| chunk.sections[s].is_some()).fold(0, |m, s| m | 1 << s))
                } else {
                    sections
                };
                // the performance layer: compressed on a worker, encoded into its places at the end of the tick
                #[cfg(feature = "perf-layer")]
                let sent = self.holder_send_chunk_deferred(world, key, tick, packet_sections);
                #[cfg(not(feature = "perf-layer"))]
                let sent = false;
                if !sent {
                    let pkt = data::chunk_packet(world, key.0, key.1, false, packet_sections);
                    self.holder_send(key, tick, &pkt);
                }
                // (the extension `server-relight`: that packet carries the light of those sections too)
                if world.server_relight {
                    world.light_marks_clear(key.0, key.1, packet_sections);
                }
                for s in 0..16 {
                    if sections & 1 << s != 0 {
                        let y0 = s << 4;
                        for (bx, by, bz) in data::block_entities_in(world, x0, y0, z0, x0 + 16, y0 + 16, z0 + 16) {
                            self.send_block_entity_update(world, key, tick, bx, by, bz);
                        }
                    }
                }
            } else {
                let pkt = data::blocks_update(world, key.0, key.1, &blocks[..n]);
                self.holder_send(key, tick, &pkt);
                for &b in blocks[..n].iter() {
                    let x = key.0 * 16 + ((b >> 12) as i32 & 15);
                    let y = b as i32 & 255;
                    let z = key.1 * 16 + ((b >> 8) as i32 & 15);
                    self.send_block_entity_update(world, key, tick, x, y, z);
                }
            }
            let h = self.chunk_map.holders.get_mut(&key).unwrap();
            h.blocks_changed = 0;
            h.dirty_sections = 0;
        }
        self.holder_send_band_changes(world, key);
    }

    /// WG-D5: the band rows that changed in a column go to the players that have the section (protocol v2): one `BlockChangeV2`, one
    /// `BlocksChangeV2`, or - more than 63 rows - the whole sections again. A player that does not have a changed section yet is poked: the
    /// window pass sends it whole (when it is wanted and not empty). Players without v2 get nothing: the vanilla packets cannot carry the row.
    fn holder_send_band_changes(&mut self, world: &mut World, key: (i32, i32)) {
        let (changes, overflow, dirty) = {
            let h = self.chunk_map.holders.get_mut(&key).unwrap();
            if h.band_changes.is_empty() && !h.band_overflow {
                return;
            }
            (std::mem::take(&mut h.band_changes), std::mem::take(&mut h.band_overflow), std::mem::take(&mut h.band_dirty))
        };
        let tick = self.ticks;
        let bounds = world.bounds();
        let (x0, z0) = (key.0 * 16, key.1 * 16);
        for eid in self.chunk_map.holders[&key].players.clone() {
            let Some(idx) = self.players.iter().position(|p| p.eid == eid) else { continue };
            if self.players[idx].pending_chunks.contains(&key) || !self.players[idx].v2.is_active_for(bounds) {
                continue;
            }
            let mut missing = false;
            if overflow {
                let mut again = Vec::new();
                for sy in (bounds.min_section()..0).chain(16..bounds.max_section()) {
                    if dirty & (1 << (sy + 8)) == 0 {
                        continue;
                    }
                    if self.players[idx].v2.has_section(key, sy) {
                        again.push(sy);
                    } else {
                        missing = true;
                    }
                }
                self.send_band_sections(world, idx, key, &again);
            } else {
                let mut mine = Vec::new();
                for &(xz, y) in &changes {
                    if self.players[idx].v2.has_section(key, y >> 4) {
                        mine.push((xz, y));
                    } else {
                        missing = true;
                    }
                }
                let value = |world: &mut World, xz: u8, y: i32| {
                    let (x, z) = (x0 + (xz >> 4) as i32, z0 + (xz & 15) as i32);
                    (x, z, world.get_block(x, y, z), world.get_block_metadata(x, y, z))
                };
                if mine.len() == 1 {
                    let (x, z, block, metadata) = value(world, mine[0].0, mine[0].1);
                    self.send(idx, tick, &mc_net::proto2::BlockChangeV2 { x, y: mine[0].1, z, block, metadata });
                } else if !mine.is_empty() {
                    let changes = mine
                        .iter()
                        .map(|&(xz, y)| {
                            let (_, _, block, metadata) = value(world, xz, y);
                            mc_net::proto2::ColumnChange { x: xz >> 4, z: xz & 15, y: y as i16, block: block as u16, metadata: metadata as u8 }
                        })
                        .collect();
                    self.send(idx, tick, &mc_net::proto2::BlocksChangeV2 { chunk_x: key.0, chunk_z: key.1, changes });
                }
                for &(xz, y) in &mine {
                    let (x, z, _, _) = value(world, xz, y);
                    if let Some(pkt) = data::block_entity_packet(world, x, y, z) {
                        self.send(idx, tick, pkt.as_ref());
                    }
                }
            }
            if missing {
                self.players[idx].v2.poke();
            }
        }
    }

    /// The extension `server-relight` (SRL-3): the chunks whose light was written and has been quiet for [`LIGHT_SETTLE_TICKS`] get
    /// the light of those sections again, as a non-full `Packet51`, after vanilla's block-change flush. Holders in creation order from
    /// a round-robin cursor; at most [`LIGHT_RESENDS_PER_TICK`] sends per tick, one per holder per [`LIGHT_RESEND_INTERVAL`] ticks.
    /// Players that still wait for the chunk are skipped (their full chunk carries the light); a holder nobody can receive from just
    /// has its marks cleared.
    fn resend_light(&mut self, world: &mut World) {
        if !world.light_marks_any() {
            return;
        }
        let n = self.chunk_map.chunks.len();
        if n == 0 {
            return;
        }
        let now = world.time;
        let tick = self.ticks;
        // SRL2-3: this tick's block changes went out with vanilla's flush and the clients relit them with vanilla's engine, unless its
        // `updateLight` bailed out (`isAreaLoaded(17)` round the change: the chunk within 3 of the edge of a client's view). Decided
        // now, where the players are when they get the change.
        let v = self.chunk_map.view_distance;
        // (only the marked chunks are looked at: the marks are few and the held chunks many; what is done to one chunk does not depend on the others)
        let mut marked: Vec<((i32, i32), u64)> = world.light_mark_keys().filter_map(|key| self.chunk_map.holders.get(&key).map(|h| (key, h.seq))).collect();
        for &(key, _) in &marked {
            let Some((_, inb, lazy, _)) = world.light_marks_split(key.0, key.1) else { continue };
            if inb | lazy == 0 {
                continue;
            }
            let bailed = self.chunk_map.holders[&key].players.iter().any(|&eid| {
                self.players.iter().find(|p| p.eid == eid).is_some_and(|p| {
                    let (pcx, pcz) = ((p.tracked_x as i32) >> 4, (p.tracked_z as i32) >> 4);
                    (key.0 - pcx).abs().max((key.1 - pcz).abs()) >= v - 3
                })
            });
            world.light_marks_settle_in_band(key.0, key.1, bailed);
        }
        if !world.light_marks_any() {
            return;
        }
        let start = self.chunk_map.light_cursor % n;
        let mut sent = 0;
        let mut next = start;
        // the marked chunks in the order of the round from `start` (the held chunks are in creation order, which `seq` follows): from the
        // chunk at `start` on, then the ones before it
        marked.retain(|&(key, _)| world.light_marks_split(key.0, key.1).is_some());
        self.chunk_map.sort_round(&mut marked, start);
        for &(key, seq) in &marked {
            let Some((oob, _, lazy, written)) = world.light_marks_split(key.0, key.1) else { continue };
            let quiet = now - written;
            if oob | lazy == 0 || quiet < LIGHT_SETTLE_TICKS {
                continue;
            }
            // (SRL2-4: sections that changed only a few cells are not worth a packet: the dust is dropped)
            let dust = world.light_marks_dust(key.0, key.1, oob | lazy, LIGHT_MIN_CELLS);
            if dust != 0 {
                world.light_marks_clear(key.0, key.1, dust);
            }
            let (oob, lazy) = (oob & !dust, lazy & !dust);
            if oob | lazy == 0 {
                continue;
            }
            let h = &self.chunk_map.holders[&key];
            let since = now - h.last_light_resend;
            if since < LIGHT_RESEND_INTERVAL {
                continue;
            }
            let receivers: Vec<u64> =
                h.players.iter().copied().filter(|&eid| !self.players.iter().any(|p| p.eid == eid && p.pending_chunks.contains(&key))).collect();
            if receivers.is_empty() {
                // (every player of the holder still waits for the chunk: the full chunk carries the light)
                world.light_marks_clear(key.0, key.1, oob | lazy);
                continue;
            }
            // (lazy light: a height moved; the clients' own relight of the column is partial, the fix waits for a quiet chunk)
            let lazy_due = quiet >= LIGHT_LAZY_SETTLE_TICKS && since >= LIGHT_LAZY_INTERVAL;
            let mut mask = oob | if lazy_due { lazy } else { 0 };
            if mask != 0 && quiet < LIGHT_FAR_QUIET {
                // (looked at every fifth tick of the chunk: where the players are changes slowly)
                if (now + key.0 as i64 * 7 + key.1 as i64 * 13).rem_euclid(5) != 0 {
                    continue;
                }
                mask &= self.light_near_sections(world, key, &receivers);
            }
            if mask == 0 {
                continue;
            }
            if sent >= LIGHT_RESENDS_PER_TICK {
                break;
            }
            // (the sections that exist: a null section drops out of the packet; never mask 0)
            let chunk = world.chunk(key.0, key.1).expect("a held chunk is loaded");
            let existing = (0..16).filter(|&s| chunk.sections[s].is_some()).fold(0, |m, s| m | 1 << s);
            world.light_marks_clear(key.0, key.1, mask);
            let mask = mask & existing;
            if mask == 0 {
                continue;
            }
            #[cfg(feature = "perf-layer")]
            let deferred = self.holder_send_chunk_deferred(world, key, tick, mask);
            #[cfg(not(feature = "perf-layer"))]
            let deferred = false;
            if !deferred {
                let pkt = data::chunk_packet(world, key.0, key.1, false, mask);
                self.light_resend_stats[3] += pkt.compressedSize as u64 * receivers.len() as u64;
                self.holder_send(key, tick, &pkt);
            }
            self.light_resend_stats[0] += 1;
            self.light_resend_stats[1] += mask.count_ones() as u64;
            self.light_resend_stats[2] += (mask & lazy).count_ones() as u64;
            self.chunk_map.holders.get_mut(&key).unwrap().last_light_resend = now;
            if let Some(log) = self.light_resend_log.as_mut() {
                log.push((tick, key.0, key.1, mask));
            }
            sent += 1;
            // (the index of the chunk: the list is sorted by `seq`)
            let at = self.chunk_map.index_of(seq);
            debug_assert_eq!(self.chunk_map.chunks[at], key);
            next = (at + 1) % n;
        }
        self.chunk_map.light_cursor = next;
    }

    /// The extension `server-relight` (SRL2-4): the sections of the chunk (bits) that one of the receivers is near, within
    /// [`LIGHT_NEAR_BLOCKS`] blocks (the distance from the player to the section's box). Nobody sees the light of the others yet:
    /// it is sent when a player comes near, or after a long quiet ([`LIGHT_FAR_QUIET`]); a chunk that is unloaded first never needs it.
    fn light_near_sections(&self, world: &World, key: (i32, i32), receivers: &[u64]) -> i32 {
        let near = LIGHT_NEAR_BLOCKS as f64;
        let gap = |p: f64, lo: f64, hi: f64| (lo - p).max(p - hi).max(0.0);
        let (x0, z0) = (key.0 as f64 * 16.0, key.1 as f64 * 16.0);
        let mut mask = 0;
        for eid in receivers {
            let Some(mc_core::entity::Entity::Player(p)) = world.entity_map.get(eid) else { continue };
            let (dx, dz) = (gap(p.base.x, x0, x0 + 16.0), gap(p.base.z, z0, z0 + 16.0));
            for sy in 0..16 {
                let dy = gap(p.base.y, sy as f64 * 16.0, sy as f64 * 16.0 + 16.0);
                if dx * dx + dy * dy + dz * dz <= near * near {
                    mask |= 1 << sy;
                }
            }
        }
        mask
    }

    /// The extension `server-relight`: a full chunk went to a player; if every other player of the holder still waits for it, the
    /// chunk's marks are met (every other client gets the full chunk later).
    pub(crate) fn light_full_chunk_sent(&mut self, world: &mut World, key: (i32, i32), to: u64) {
        let Some(h) = self.chunk_map.holders.get(&key) else { return };
        // (a player that has the chunk already and was not sent it now still lacks the light)
        let all = h.players.iter().all(|&eid| eid == to || self.players.iter().any(|p| p.eid == eid && p.pending_chunks.contains(&key)));
        if all {
            world.light_marks_clear(key.0, key.1, 0xFFFF);
        }
    }

    /// `ChunkHolder.sendBlockEntityUpdate` for the block entity at the position, if there is one with an update packet.
    fn send_block_entity_update(&mut self, world: &mut World, key: (i32, i32), tick: i32, x: i32, y: i32, z: i32) {
        if let Some(pkt) = data::block_entity_packet(world, x, y, z) {
            self.holder_send(key, tick, pkt.as_ref());
        }
    }

    /// `ChunkMap.tick()`.
    pub(crate) fn chunk_map_tick_impl(&mut self, world: &mut World) {
        self.drain_changes(world);
        if self.wanted_view != self.chunk_map.view_distance {
            let v = self.wanted_view;
            self.chunk_map_resize_view(world, v);
        }
        let t = world.time;
        if t - self.chunk_map.last_update_time > 8000 {
            self.chunk_map.last_update_time = t;
            for key in self.chunk_map.chunks.clone() {
                self.holder_send_changes(world, key);
                self.update_inhabited_time(world, key);
            }
        } else {
            for key in self.chunk_map.dirty.clone() {
                self.holder_send_changes(world, key);
            }
        }
        self.chunk_map.dirty.clear();
        self.proto2_send_band_light(world);
        if world.server_relight {
            self.resend_light(world);
        }
        // (the overworld has a spawn point: its chunks stay loaded without players; the Nether's all go)
        if self.chunk_map.players.is_empty() && world.dimension != 0 {
            world.unload_all_chunks();
        }
    }

    /// A live change of the view distance, as 1.8's `PlayerManager.setPlayerViewRadius`: every player of this chunk map gets the ring between the old and the
    /// new square added (the client is sent those chunks, nearest first), or the ring removed (the client is told to drop them; a far chunk the far ring
    /// still wants stays as a far chunk). The tracking range and the random-tick radius follow.
    pub(crate) fn chunk_map_resize_view(&mut self, world: &mut World, new: i32) {
        let old = self.chunk_map.view_distance;
        if new == old {
            return;
        }
        self.drain_changes(world);
        self.chunk_map.view_distance = new;
        self.entity_map.set_view_distance(new * 16 - 16);
        if world.held_view.is_some() {
            world.held_view = Some(new);
        }
        for eid in self.chunk_map.players.clone() {
            let Some(idx) = self.players.iter().position(|p| p.eid == eid) else { continue };
            let (tx, tz) = (self.players[idx].tracked_x, self.players[idx].tracked_z);
            let (cx, cz) = ((tx as i32) >> 4, (tz as i32) >> 4);
            if new > old {
                world.prefetch_around(cx, cz, new + 2);
                for gx in cx - new..=cx + new {
                    for gz in cz - new..=cz + new {
                        if !Self::within_view(gx, gz, cx, cz, old) {
                            self.get_holder(world, gx, gz, true);
                            self.holder_add_player(world, (gx, gz), eid);
                        }
                    }
                }
            } else {
                self.far_begin_move(idx, cx, cz);
                for gx in cx - old..=cx + old {
                    for gz in cz - old..=cz + old {
                        if !Self::within_view(gx, gz, cx, cz, new) && self.get_holder(world, gx, gz, false) {
                            self.holder_remove_player(world, (gx, gz), eid);
                        }
                    }
                }
                self.far_end_move(idx);
            }
            self.far_view_changed(idx);
            self.track_new_loaded_chunks(world, eid, tx, tz);
        }
    }

    /// `ChunkMap.addPlayer(player)`.
    pub(crate) fn chunk_map_add_player(&mut self, world: &mut World, eid: u64, x: f64, z: f64) {
        self.drain_changes(world);
        let (cx, cz) = ((x as i32) >> 4, (z as i32) >> 4);
        let v = self.chunk_map.view_distance;
        // (SRV-RD: the client starts a new world: it holds no far chunk)
        if let Some(idx) = self.players.iter().position(|p| p.eid == eid) {
            self.far_reset(idx);
        }
        // the performance layer: the view square and a margin are about to be generated
        world.prefetch_around(cx, cz, v + 2);
        for gx in cx - v..=cx + v {
            for gz in cz - v..=cz + v {
                self.get_holder(world, gx, gz, true);
                self.holder_add_player(world, (gx, gz), eid);
            }
        }
        self.chunk_map.players.push(eid);
        self.track_new_loaded_chunks(world, eid, x, z);
    }

    /// `ChunkMap.removePlayer(player)`.
    pub(crate) fn chunk_map_remove_player(&mut self, world: &mut World, eid: u64) {
        let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
        let (cx, cz) = ((self.players[idx].tracked_x as i32) >> 4, (self.players[idx].tracked_z as i32) >> 4);
        let v = self.chunk_map.view_distance;
        for gx in cx - v..=cx + v {
            for gz in cz - v..=cz + v {
                if self.chunk_map.holders.contains_key(&(gx, gz)) {
                    self.holder_remove_player(world, (gx, gz), eid);
                }
            }
        }
        self.chunk_map.players.retain(|&p| p != eid);
    }

    /// `ChunkMap.isChunkWithinView(chunkX, chunkZ, playerChunkX, playerChunkZ, view)`.
    fn within_view(cx: i32, cz: i32, px: i32, pz: i32, v: i32) -> bool {
        let (dx, dz) = (cx - px, cz - pz);
        if dx < -v || dx > v {
            false
        } else {
            dz >= -v && dz <= v
        }
    }

    /// `ChunkMap.movePlayer(player)`: crossing into another chunk (after 8 blocks of drift) adds and removes holders.
    pub(crate) fn chunk_map_move_player(&mut self, world: &mut World, eid: u64) {
        self.drain_changes(world);
        let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
        let (x, z) = match &world.entity_map[&eid] {
            mc_core::entity::Entity::Player(p) => (p.base.x, p.base.z),
            _ => unreachable!(),
        };
        let (cx, cz) = ((x as i32) >> 4, (z as i32) >> 4);
        // the performance layer: the chunks ahead (a no-op until the player's chunk changes)
        world.prefetch_around(cx, cz, self.chunk_map.view_distance + 2);
        let (tx, tz) = (self.players[idx].tracked_x, self.players[idx].tracked_z);
        let (dx, dz) = (tx - x, tz - z);
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let far = !(dx * dx + dz * dz < 64.0);
        if far {
            self.far_begin_move(idx, cx, cz);
            let (ox, oz) = ((tx as i32) >> 4, (tz as i32) >> 4);
            let v = self.chunk_map.view_distance;
            let (ddx, ddz) = (cx - ox, cz - oz);
            if ddx != 0 || ddz != 0 {
                for gx in cx - v..=cx + v {
                    for gz in cz - v..=cz + v {
                        if !Self::within_view(gx, gz, ox, oz, v) {
                            self.get_holder(world, gx, gz, true);
                            self.holder_add_player(world, (gx, gz), eid);
                        }
                        if !Self::within_view(gx - ddx, gz - ddz, cx, cz, v) && self.get_holder(world, gx - ddx, gz - ddz, false) {
                            self.holder_remove_player(world, (gx - ddx, gz - ddz), eid);
                        }
                    }
                }
                self.far_end_move(idx);
                self.track_new_loaded_chunks(world, eid, x, z);
                self.players[idx].tracked_x = x;
                self.players[idx].tracked_z = z;
            }
            self.far_end_move(idx);
        }
        // the world's player positions (random ticks, spawning) follow
        // (a player that left the End is off the list already)
        if let Some(i) = world.player_ids.iter().position(|&e| e == eid) {
            let (px, py, pz) = match &world.entity_map[&eid] {
                mc_core::entity::Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
                _ => unreachable!(),
            };
            world.players[i] = (px, py, pz);
        }
    }

    /// `ChunkMap.trackNewLoadedChunks(player)`: the player's pending chunks, re-ordered nearest first (a spiral).
    pub(crate) fn track_new_loaded_chunks(&mut self, world: &mut World, eid: u64, x: f64, z: f64) {
        let idx = self.players.iter().position(|p| p.eid == eid).unwrap();
        let old = self.players[idx].pending_chunks.clone();
        let (mut k, v) = (0usize, self.chunk_map.view_distance);
        let (px, pz) = ((x as i32) >> 4, (z as i32) >> 4);
        let (mut dx, mut dz) = (0, 0);
        self.players[idx].pending_chunks.clear();
        let visit = |net: &mut Net, world: &mut World, gx: i32, gz: i32| {
            net.get_holder(world, gx, gz, true);
            if old.contains(&(gx, gz)) {
                net.players[idx].pending_chunks.push((gx, gz));
            }
        };
        visit(self, world, px, pz);
        for ring in 1..=v * 2 {
            for _ in 0..2 {
                let d = ADJACENT[k % 4];
                k += 1;
                for _ in 0..ring {
                    dx += d[0];
                    dz += d[1];
                    visit(self, world, px + dx, pz + dz);
                }
            }
        }
        let d = ADJACENT[k % 4];
        for _ in 0..v * 2 {
            dx += d[0];
            dz += d[1];
            visit(self, world, px + dx, pz + dz);
        }
    }
}

impl ServerHooks for Net {
    fn entity_event(&mut self, world: &mut World, event: mc_core::world::EntityEvent) {
        self.entity_event_impl(world, event);
    }

    fn player_tick(&mut self, world: &mut World, p: &mut mc_core::entity::PlayerEntity) {
        self.server_player_tick(world, p);
    }

    fn chunk_map_tick(&mut self, world: &mut World) {
        self.chunk_map_tick_impl(world);
    }

    fn command_block_run(&mut self, world: &mut World, x: i32, y: i32, z: i32) -> i32 {
        self.command_block_run_impl(world, x, y, z)
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod light_round_tests {
    //! SRL resend pass: the marked chunks are met in the order of a walk of the held chunks from the cursor, and a chunk's index is found
    //! from its `seq`, through holders added and removed anywhere in the list.
    use super::*;

    fn remove(m: &mut ChunkMap, key: (i32, i32)) {
        m.holders.remove(&key).unwrap();
        let i = m.chunks.iter().position(|&c| c == key).unwrap();
        m.chunks.remove(i);
    }

    #[test]
    fn the_marked_chunks_come_in_the_order_of_the_walk_from_the_cursor() {
        let mut m = ChunkMap::new(10);
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = move |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % n
        };
        let mut next_key = 0;
        for round in 0..300 {
            // some holders are added (at the end) and some go (anywhere), like a player walking
            for _ in 0..rnd(6) {
                m.add_holder((next_key, -next_key));
                next_key += 1;
            }
            for _ in 0..rnd(5) {
                if m.chunks.len() > 1 {
                    let key = m.chunks[rnd(m.chunks.len() as u64) as usize];
                    remove(&mut m, key);
                }
            }
            let n = m.chunks.len();
            if n == 0 {
                continue;
            }
            // a set of marked chunks (a few, or all) and a cursor (any value, as the pass keeps it)
            let all = round % 7 == 0;
            let marked_keys: Vec<(i32, i32)> = m.chunks.iter().copied().filter(|_| all || rnd(8) == 0).collect();
            let cursor = rnd(n as u64 * 3) as usize;
            let start = cursor % n;
            // the old pass: walk every held chunk from `start`, keep the marked ones, remember the index
            let old: Vec<((i32, i32), usize)> = (0..n)
                .map(|i| (start + i) % n)
                .filter(|&at| marked_keys.contains(&m.chunks[at]))
                .map(|at| (m.chunks[at], at))
                .collect();
            // the new one: the marks in any order (reversed here), sorted by `seq`
            let mut marked: Vec<((i32, i32), u64)> = marked_keys.iter().rev().map(|&k| (k, m.holders[&k].seq)).collect();
            m.sort_round(&mut marked, start);
            let new: Vec<((i32, i32), usize)> = marked.iter().map(|&(k, seq)| (k, m.index_of(seq))).collect();
            assert_eq!(new, old, "round {round}, {n} chunks, start {start}");
        }
    }
}
