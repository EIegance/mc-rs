//! The performance layer (feature `perf-layer`, PERF.md round 2): chunk-batch packets compressed on worker threads.
//!
//! `ServerPlayerEntity.tick` builds a `WorldChunksPacket` from up to five pending chunks. The chunk bytes are taken
//! where vanilla takes them (`write_chunk_data`, on the tick thread, at that moment of the tick); only their zlib
//! compression (`deflate_into_input_sized`: the same zlib at level 6, so the same bytes) runs on a worker while the
//! tick goes on. The packet's place in the player's packet stream is reserved when it is sent, and the packet is
//! encoded into that place at the end of the server tick ([`Net::resolve_deferred`]), before anything reads the
//! stream (the socket layer, the tests' packet logs). So every player gets the same bytes in the same order.

use crate::{data, fnv, Net, Sent};
use mc_core::world::World;
use mc_net::packets::WorldChunks;
use mc_net::{Out, Packet};

/// A packet waiting for its compressed data: where it goes in the player's stream.
#[derive(Debug)]
pub struct Deferred {
    /// The job's key in the pool.
    key: u64,
    /// Network mode: the outbox offset; log mode: the index of its placeholder in `sent`.
    at: usize,
    packet: WorldChunks,
}

pub(crate) type ZlibPool = mc_core::perf::pool::Pool<u64, Vec<u8>, Vec<u8>>;

impl Net {
    /// [`data::chunks_packet`] sent to player `idx`, with the compression on a worker (see the module docs). False:
    /// the layer is off; the caller sends it inline.
    pub(crate) fn send_chunks_deferred(&mut self, world: &World, idx: usize, tick: i32, list: &[(i32, i32)]) -> bool {
        let cfg = mc_core::perf::config();
        // (between ticks the log tick is pinned and nothing resolves until the next tick ends: send inline)
        if !cfg.enabled || self.log_tick.is_some() {
            return false;
        }
        let (packet, all) = data::chunks_packet_parts(world, list);
        if self.chunk_zlib.is_none() {
            self.chunk_zlib = Some(Box::new(ZlibPool::new("chunk-zlib", cfg.workers, usize::MAX, cfg.jitter, || (), |_, _, all: Vec<u8>| {
                data::deflate_into_input_sized(&all)
            })));
        }
        let key = self.next_deferred;
        self.next_deferred += 1;
        let queued = self.chunk_zlib.as_mut().unwrap().submit(key, all);
        assert!(queued, "a chunk packet's compression is always queued");
        let net_mode = self.net_mode;
        let p = &mut self.players[idx];
        let at = if net_mode {
            p.outbox.len()
        } else {
            // a placeholder, filled in by resolve_deferred
            p.sent.push(Sent { tick, id: packet.id(), len: 0, hash: 0, bytes: None });
            p.sent.len() - 1
        };
        p.deferred.push(Deferred { key, at, packet });
        true
    }

    /// Encodes every deferred packet into its place (all players, the departed ones too), in order. Called at the end
    /// of each server tick.
    pub fn resolve_deferred(&mut self) {
        let Some(pool) = self.chunk_zlib.as_mut() else { return };
        let net_mode = self.net_mode;
        let keep_up_to = self.keep_bytes_up_to;
        for p in self.players.iter_mut().chain(self.departed.iter_mut()) {
            let mut shift = 0usize;
            for d in std::mem::take(&mut p.deferred) {
                let compressed = match pool.take_or_withdraw(&d.key) {
                    Ok(c) => c,
                    Err(Some(all)) => data::deflate_into_input_sized(&all),
                    Err(None) => panic!("chunk packet {} lost (its compression panicked)", d.key),
                };
                let mut packet = d.packet;
                data::finish_chunks_packet(&mut packet, compressed);
                let mut o = Out::new();
                packet.write(&mut o).expect("a server packet encodes");
                if net_mode {
                    let mut bytes = Vec::with_capacity(o.buf.len() + 1);
                    bytes.push(packet.id());
                    bytes.extend_from_slice(&o.buf);
                    let at = d.at + shift;
                    shift += bytes.len();
                    p.outbox.splice(at..at, bytes);
                } else {
                    let s = &mut p.sent[d.at];
                    s.len = o.buf.len();
                    s.hash = fnv(&o.buf);
                    s.bytes = (o.buf.len() <= keep_up_to).then(|| o.buf.clone());
                }
            }
        }
    }
}
