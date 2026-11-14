//! Region-file work off the tick thread (PERF.md round 2): chunk reads parsed ahead of need, chunk writes compressed
//! behind. The region files stay in memory and on the tick thread ([`crate::world::storage::RegionStorage`]); only
//! pure byte work moves:
//!
//! - **Read-ahead.** For a chunk about to load, the tick thread snapshots its stored bytes (`chunk_stream`) and its
//!   sector range; a worker inflates and parses the NBT (`ChunkStream::read_nbt`, the function the inline read
//!   calls). The result is used only while the stored bytes are unchanged: every write to the region discards the
//!   read-aheads whose sectors it overwrites (its old and new range) and the written chunk's own. Sectors of other
//!   chunks are never touched by a write, so the result equals what an inline read would parse.
//! - **Write-behind compression.** A chunk write hands the NBT bytes to a worker (zlib, the same library and level as
//!   inline: the same bytes) and queues the write. Queued writes are applied to the region file in their order -
//!   sector allocation depends on it - before anything reads or writes that region (a read sees every write before
//!   it, as vanilla's `ChunkIo.queuedChunks`), before a flush, and as soon as they are ready.

use super::pool::Pool;
use crate::nbt::NbtCompound;
use crate::region::ChunkStream;
use std::collections::VecDeque;

/// A read-ahead's stored location: region, first sector, sector count.
#[derive(Clone, Copy)]
pub struct Span {
    pub region: (i32, i32),
    pub start: i32,
    pub count: i32,
}

impl Span {
    pub fn overlaps(&self, region: (i32, i32), start: i32, count: i32) -> bool {
        self.region == region && self.start < start + count && start < self.start + self.count
    }
}

pub struct RegionIo {
    reads: Pool<(i32, i32), ChunkStream, Option<NbtCompound>>,
    /// The span each submitted read-ahead was taken from.
    spans: crate::pos_hash::ChunkMap<Span>,
    writes: Pool<u64, Vec<u8>, Vec<u8>>,
    /// Writes not applied yet, in order: (sequence, cx, cz).
    pub(crate) pending: VecDeque<(u64, i32, i32)>,
    next_seq: u64,
}

impl RegionIo {
    pub fn new(cfg: super::PerfConfig) -> Self {
        let reads = Pool::new("region-read", cfg.workers, 512, cfg.jitter, || (), |_, _, s: ChunkStream| {
            s.read_nbt().ok().map(|n| n.compound)
        });
        // (no cap that refuses: a write must always be queued; the pool's cap only limits read-like work)
        let writes = Pool::new("region-zlib", cfg.workers, usize::MAX, cfg.jitter, || (), |_, _, bytes: Vec<u8>| {
            crate::compression::compress_chunk(&bytes)
        });
        Self { reads, spans: Default::default(), writes, pending: VecDeque::new(), next_seq: 0 }
    }

    /// Queues the parse of a chunk's stored bytes (false if known or full).
    pub fn read_ahead(&mut self, cx: i32, cz: i32, span: Span, stream: ChunkStream) -> bool {
        if self.spans.contains_key(&(cx, cz)) {
            return false;
        }
        if self.reads.submit((cx, cz), stream) {
            self.spans.insert((cx, cz), span);
            true
        } else {
            false
        }
    }

    pub fn has_read_ahead(&self, cx: i32, cz: i32) -> bool {
        self.spans.contains_key(&(cx, cz))
    }

    /// The parsed chunk, if a read-ahead of the current bytes exists (`Some(None)`: they do not parse).
    pub fn take_read(&mut self, cx: i32, cz: i32) -> Option<Option<NbtCompound>> {
        self.spans.remove(&(cx, cz))?;
        self.reads.take(&(cx, cz))
    }

    /// A write to `region` replaced the sectors `start .. start + count` (and chunk (cx, cz)'s bytes): the
    /// read-aheads taken from them are dropped.
    pub fn invalidate(&mut self, cx: i32, cz: i32, region: (i32, i32), ranges: &[(i32, i32)]) {
        let mut gone: Vec<(i32, i32)> = self
            .spans
            .iter()
            .filter(|(_, s)| ranges.iter().any(|&(a, n)| s.overlaps(region, a, n)))
            .map(|(&k, _)| k)
            .collect();
        gone.push((cx, cz));
        for k in gone {
            if self.spans.remove(&k).is_some() {
                self.reads.discard(&k);
            }
        }
    }

    /// Queues a write's compression; the write itself is applied later, in order.
    pub fn queue_write(&mut self, cx: i32, cz: i32, nbt: Vec<u8>) {
        let seq = self.next_seq;
        self.next_seq += 1;
        let queued = self.writes.submit(seq, nbt);
        assert!(queued, "a write is always queued");
        self.pending.push_back((seq, cx, cz));
    }

    /// The compressed bytes of a queued write (waits for its worker; compresses inline if it was still queued).
    pub fn take_write(&mut self, seq: u64) -> Vec<u8> {
        match self.writes.take_or_withdraw(&seq) {
            Ok(c) => c,
            Err(Some(nbt)) => crate::compression::compress_chunk(&nbt),
            Err(None) => panic!("write {seq} lost (its compression panicked)"),
        }
    }

    /// Whether the oldest queued write's compression is done (it can be applied without waiting).
    pub fn front_ready(&self) -> bool {
        self.pending.front().is_some_and(|&(seq, _, _)| self.writes.is_done(&seq))
    }

    pub fn stats(&self) -> (super::pool::PoolStats, super::pool::PoolStats) {
        (self.reads.stats, self.writes.stats)
    }
}
