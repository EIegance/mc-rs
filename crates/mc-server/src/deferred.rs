//! The performance layer (feature `perf-layer`, PERF.md rounds 2 and 6): chunk packets compressed on worker threads.
//!
//! Two packets carry zlib-compressed chunk data:
//! - `ServerPlayerEntity.tick` builds a `WorldChunksPacket` (56) from up to five pending chunks (round 2);
//! - `ChunkHolder.sendChanges` sends a whole `WorldChunkPacket` (51) of the dirty sections when 64 blocks of a chunk
//!   changed in a tick (round 6: population next to a chunk the players already have does that all the time, and
//!   with several players exploring it was the largest compression cost left on the tick thread).
//!
//! The chunk bytes are taken where vanilla takes them (`write_chunk_data`, on the tick thread, at that moment of the
//! tick); only their zlib compression (`deflate_into_input_sized`: the same zlib at level 6, so the same bytes) runs
//! on a worker while the tick goes on. The packet's place in each receiving player's packet stream is reserved when
//! it is sent, and the packet is encoded into those places at the end of the server tick ([`Net::resolve_deferred`]),
//! before anything reads the streams (the socket layer, the tests' packet logs). So every player gets the same bytes
//! in the same order. A packet 51 goes to every player of the chunk's holder: one job, one encoding, the same bytes
//! in each of their streams.

use crate::shared_chunks::{bulk_head, key_of, Found};
use crate::{data, fnv, Net, Sent};
use mc_core::pos_hash::PosMap as HashMap;
use mc_core::world::World;
use mc_net::packets::{WorldChunk, WorldChunks};
use mc_net::{Out, Packet};
use std::sync::Arc;

/// A packet waiting for its compressed data: where it goes in one player's stream.
#[derive(Debug)]
pub struct Deferred {
    /// The job's key in the pool (and in `Net::deferred_packets`).
    key: u64,
    /// Network mode: the outbox offset; log mode: the index of its placeholder in `sent`.
    at: usize,
}

/// The packet of a job, without its compressed data.
#[derive(Debug)]
pub(crate) enum DeferredPacket {
    Chunks(WorldChunks),
    Chunk(WorldChunk),
}

impl DeferredPacket {
    fn id(&self) -> u8 {
        match self {
            Self::Chunks(p) => p.id(),
            Self::Chunk(p) => p.id(),
        }
    }

    /// The packet with its data, encoded (`id` excluded).
    fn finish(self, compressed: Vec<u8>) -> Vec<u8> {
        let mut o = Out::new();
        match self {
            Self::Chunks(mut p) => {
                data::finish_chunks_packet(&mut p, compressed);
                p.write(&mut o).expect("a server packet encodes");
            }
            Self::Chunk(mut p) => {
                p.compressedSize = compressed.len() as i32;
                p.compressedData = Some(compressed);
                p.write(&mut o).expect("a server packet encodes");
            }
        }
        o.buf
    }
}

pub(crate) type ZlibPool = mc_core::perf::pool::Pool<u64, Arc<Vec<u8>>, Vec<u8>>;

impl Net {
    /// Queues the compression of `all` and returns the job's key (the pool is made on first use).
    fn submit_zlib(&mut self, all: Arc<Vec<u8>>, packet: DeferredPacket) -> u64 {
        let cfg = mc_core::perf::config();
        if self.chunk_zlib.is_none() {
            self.chunk_zlib = Some(Box::new(ZlibPool::new("chunk-zlib", cfg.workers, usize::MAX, cfg.jitter, || (), |_, _, all: Arc<Vec<u8>>| {
                data::deflate_into_input_sized(&all)
            })));
        }
        let key = self.next_deferred;
        self.next_deferred += 1;
        let queued = self.chunk_zlib.as_mut().unwrap().submit(key, all);
        assert!(queued, "a chunk packet's compression is always queued");
        self.deferred_packets.insert(key, packet);
        key
    }

    /// Reserves the place of job `key`'s packet in player `idx`'s stream (what [`Net::send`] would have written now).
    fn reserve(&mut self, idx: usize, tick: i32, key: u64, id: u8) {
        let net_mode = self.net_mode;
        let p = &mut self.players[idx];
        let at = if net_mode {
            p.outbox.len()
        } else {
            // a placeholder, filled in by resolve_deferred
            p.sent.push(Sent { tick, id, len: 0, hash: 0, bytes: None });
            p.sent.len() - 1
        };
        p.deferred.push(Deferred { key, at });
    }

    /// Whether a packet may be deferred now (the layer is on, and the log tick is not pinned: between ticks nothing
    /// resolves until the next tick ends, so such a packet is sent inline).
    fn may_defer(&self) -> bool {
        mc_core::perf::config().enabled && self.log_tick.is_none()
    }

    /// [`data::chunks_packet`] sent to player `idx`, with the compression on a worker (see the module docs). False:
    /// the layer is off; the caller sends it inline.
    pub(crate) fn send_chunks_deferred(&mut self, world: &World, idx: usize, tick: i32, list: &[(i32, i32)]) -> bool {
        // (HZ-4: nothing to compress for a memory connection: the caller stores the bytes inline)
        if !self.may_defer() || self.raw_chunks_for(idx) {
            return false;
        }
        let (mut packet, all) = data::chunks_packet_parts(world, list);
        self.chunks_raw_last = all.len();
        let id = packet.id();
        let all = Arc::new(all);
        // (SHARED-CHUNK-PACKETS: another player was sent these very bytes: its compression is reused, finished or still running)
        let memo = self.memo_on().then(|| {
            let head = bulk_head(&packet);
            let key = key_of(&head, &all);
            (key, head)
        });
        let mut record = None;
        if let Some((key, head)) = memo {
            match self.chunk_memo.lookup(key, &head, &all, tick) {
                Found::Done(c) => {
                    data::finish_chunks_packet(&mut packet, (*c).clone());
                    self.send(idx, tick, &packet);
                    return true;
                }
                Found::Pending(job) => {
                    self.reserve(idx, tick, job, id);
                    return true;
                }
                Found::Absent => record = Some((key, head)),
                Found::Collision => {}
            }
        }
        let job = self.submit_zlib(all.clone(), DeferredPacket::Chunks(packet));
        if let Some((key, head)) = record {
            self.chunk_memo.insert_pending(key, head, all, job, tick);
        }
        self.reserve(idx, tick, job, id);
        true
    }

    /// `ChunkHolder.sendToPlayers(new WorldChunkPacket(chunk, false, sections))` (`holder_send` of
    /// [`data::chunk_packet`]) with the compression on a worker: one job for every player of the holder that does not
    /// still wait for the chunk itself. False: the layer is off; the caller sends it inline.
    pub(crate) fn holder_send_chunk_deferred(&mut self, world: &World, key: (i32, i32), tick: i32, sections: i32) -> bool {
        if !self.may_defer() {
            return false;
        }
        // (the packet's data is taken now, as `data::chunk_packet` takes it, whoever receives it)
        let (packet, bytes) = data::chunk_packet_parts(world, key.0, key.1, false, sections);
        let receivers: Vec<usize> = self.chunk_map.holders[&key]
            .players
            .iter()
            .map(|&eid| self.players.iter().position(|p| p.eid == eid).unwrap())
            .filter(|&idx| !self.players[idx].pending_chunks.contains(&key))
            .collect();
        if receivers.is_empty() {
            return true;
        }
        let id = packet.id();
        let job = self.submit_zlib(Arc::new(bytes), DeferredPacket::Chunk(packet));
        for idx in receivers {
            self.reserve(idx, tick, job, id);
        }
        true
    }

    /// Encodes every deferred packet into its places (all players, the departed ones too), in order. Called at the end
    /// of each server tick, and whenever the streams are looked at.
    pub fn resolve_deferred(&mut self) {
        let Some(pool) = self.chunk_zlib.as_mut() else { return };
        if self.deferred_packets.is_empty() {
            return;
        }
        let net_mode = self.net_mode;
        let keep_up_to = self.keep_bytes_up_to;
        // each job's encoded packet (id first), made once and copied into every stream that has a place for it
        let mut encoded: HashMap<u64, Vec<u8>> = HashMap::default();
        let packets = &mut self.deferred_packets;
        let memo = &mut self.chunk_memo;
        for p in self.players.iter_mut().chain(self.departed.iter_mut()) {
            let mut shift = 0usize;
            // (`closed_at` is an outbox offset of the stream without these packets: every one placed before it moves it on)
            let closed0 = p.closed_at;
            let mut closed_shift = 0usize;
            for d in std::mem::take(&mut p.deferred) {
                let bytes = encoded.entry(d.key).or_insert_with(|| {
                    let compressed = match pool.take_or_withdraw(&d.key) {
                        Ok(c) => c,
                        Err(Some(all)) => data::deflate_into_input_sized(&all),
                        Err(None) => panic!("chunk packet {} lost (its compression panicked)", d.key),
                    };
                    // (SHARED-CHUNK-PACKETS: the players that come next get these bytes without a compression)
                    if memo.waits_for(d.key) {
                        memo.job_done(d.key, &Arc::new(compressed.clone()));
                    }
                    let packet = packets.remove(&d.key).expect("a deferred packet");
                    let id = packet.id();
                    let body = packet.finish(compressed);
                    let mut bytes = Vec::with_capacity(body.len() + 1);
                    bytes.push(id);
                    bytes.extend_from_slice(&body);
                    bytes
                });
                if net_mode {
                    let at = d.at + shift;
                    shift += bytes.len();
                    if closed0.is_some_and(|c| d.at < c) {
                        closed_shift += bytes.len();
                    }
                    p.outbox.splice(at..at, bytes.iter().copied());
                } else {
                    let body = &bytes[1..];
                    let s = &mut p.sent[d.at];
                    s.len = body.len();
                    s.hash = fnv(body);
                    s.bytes = (body.len() <= keep_up_to).then(|| body.to_vec());
                }
            }
            if let Some(c) = closed0 {
                p.closed_at = Some(c + closed_shift);
            }
        }
        self.deferred_packets.clear();
    }
}
