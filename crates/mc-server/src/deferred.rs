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

use crate::shared_chunks::Shared;
use crate::{data, fnv, Net, Sent};
use mc_core::pos_hash::PosMap as HashMap;
use mc_core::world::World;
use mc_net::packets::{WorldChunk, WorldChunks};
use mc_net::{Out, Packet};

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

/// A compression job's input: the chunk bytes, whether the memo of shared compressions is asked (SHARED-CHUNK-PACKETS), and whether the
/// receivers read zstd (ZSTD-WIRE: such a job skips the memo, level 1 costs less than hashing and sharing the bytes).
pub(crate) type ZlibJob = (Vec<u8>, bool, bool);

pub(crate) type ZlibPool = mc_core::perf::pool::Pool<u64, ZlibJob, Vec<u8>>;

/// The compression of one job: `data::deflate_into_input_sized`, through the memo when another player may have the same bytes.
fn zlib_job(memo: &Shared, (all, share, zstd): &ZlibJob) -> Vec<u8> {
    if *zstd {
        data::compress_wire(all, true)
    } else if *share {
        (*memo.compress(all, data::deflate_into_input_sized)).clone()
    } else {
        data::deflate_into_input_sized(all)
    }
}

impl Net {
    /// Queues the compression of `all` and returns the job's key (the pool is made on first use).
    fn submit_zlib(&mut self, all: Vec<u8>, share: bool, zstd: bool, packet: DeferredPacket) -> u64 {
        let cfg = mc_core::perf::config();
        if self.chunk_zlib.is_none() {
            let memo = self.chunk_memo.clone();
            self.chunk_zlib = Some(Box::new(ZlibPool::new("chunk-zlib", cfg.workers, usize::MAX, cfg.jitter, || (), move |_, _, job: ZlibJob| zlib_job(&memo, &job))));
        }
        let key = self.next_deferred;
        self.next_deferred += 1;
        let queued = self.chunk_zlib.as_mut().unwrap().submit(key, (all, share, zstd));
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
        // (FALLBACKS F3: a client that lacks ids the chunks hold is sent a rewritten copy inline, see `fallback_sub`; chunks of vanilla ids only are deferred as for anyone)
        if !self.may_defer() || self.raw_chunks_for(idx) || (self.fallback_sub_for(idx) && {
                let level = self.players[idx].fb_level;
                list.iter().any(|&(cx, cz)| world.chunk(cx, cz).is_none_or(|c| crate::fallback_sub::chunk_has_foreign(c, level)))
            }) {
            return false;
        }
        let (packet, all) = data::chunks_packet_parts(world, list);
        self.chunks_raw_last = all.len();
        let id = packet.id();
        // (SHARED-CHUNK-PACKETS: with two players or more the worker asks the memo: the players that are sent the same bytes share one deflate)
        let share = self.memo_on();
        if share {
            self.chunk_memo.set_tick(tick);
        }
        let zstd = self.wire_zstd(idx);
        let key = self.submit_zlib(all, share, zstd, DeferredPacket::Chunks(packet));
        self.reserve(idx, tick, key, id);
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
        // (FALLBACKS F3: one encoding for every receiver cannot serve a client that lacks ids the chunk holds: all are sent inline)
        // (a row that applies at a level applies below it too: the lowest level of the receivers that are sub'd decides)
        let lowest = receivers.iter().filter(|&&idx| self.fallback_sub_for(idx)).map(|&idx| self.players[idx].fb_level).min();
        if lowest.is_some_and(|level| world.chunk(key.0, key.1).is_none_or(|c| crate::fallback_sub::chunk_has_foreign(c, level))) {
            return false;
        }
        let id = packet.id();
        // (ZSTD-WIRE: the receivers that read zstd get their own job; with none of them the one zlib job is what it always was)
        let (zstd_rx, zlib_rx): (Vec<usize>, Vec<usize>) = receivers.into_iter().partition(|&idx| self.wire_zstd(idx));
        if !zstd_rx.is_empty() {
            let job = self.submit_zlib(bytes.clone(), false, true, DeferredPacket::Chunk(packet.clone()));
            for idx in zstd_rx {
                self.reserve(idx, tick, job, id);
            }
        }
        if !zlib_rx.is_empty() {
            let job = self.submit_zlib(bytes, false, false, DeferredPacket::Chunk(packet));
            for idx in zlib_rx {
                self.reserve(idx, tick, job, id);
            }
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
        let memo = &self.chunk_memo;
        for p in self.players.iter_mut().chain(self.departed.iter_mut()) {
            let mut shift = 0usize;
            // (`closed_at` is an outbox offset of the stream without these packets: every one placed before it moves it on)
            let closed0 = p.closed_at;
            let mut closed_shift = 0usize;
            for d in std::mem::take(&mut p.deferred) {
                let bytes = encoded.entry(d.key).or_insert_with(|| {
                    let compressed = match pool.take_or_withdraw(&d.key) {
                        Ok(c) => c,
                        Err(Some(job)) => zlib_job(memo, &job),
                        Err(None) => panic!("chunk packet {} lost (its compression panicked)", d.key),
                    };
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
