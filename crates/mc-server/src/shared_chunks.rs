//! SHARED-CHUNK-PACKETS (server performance, no setting: the bytes on the wire are today's): the zlib compression of chunk data is a pure
//! function of the bytes it is given, and two players that load the same area are given the same bytes. A [`Memo`] keeps what the compression
//! made for a short while, keyed by the exact input (and the packet head that goes with it), so the second player (and the third ...) to
//! receive the same data - in the same tick or a few ticks later - gets the first one's compressed bytes instead of a second deflate.
//!
//! Nothing here needs an invalidation: the key IS the content. A block, light or biome change makes the bytes different, so they hash to
//! another entry; a lookup also compares the whole input (a hash only picks the slot), so a collision is a miss, never a wrong packet. The
//! entries are bounded: they leave [`TTL_TICKS`] after their last use and the memo never holds more than [`CAP_BYTES`] (oldest first).
//! With fewer than two players on the server nothing can be shared and the memo is not touched (no hashing, no copies).
//!
//! Two memos live in a [`crate::Net`]: the bulk chunk packet (56; the job may still be compressing on a worker: [`State::Pending`]) and the
//! protocol v2 band sections (240; compressed inline).

use std::collections::HashMap;
use std::sync::Arc;

/// An entry leaves the memo this many ticks after it was last used (10 s: the players that share a load are at it together).
pub const TTL_TICKS: i32 = 200;
/// The most input + output bytes the memo holds.
pub const CAP_BYTES: usize = 48 << 20;

/// What a lookup found.
pub enum Found {
    /// The compressed bytes of this exact input.
    Done(Arc<Vec<u8>>),
    /// The input is being compressed: the job (its packet is in `Net::deferred_packets`).
    Pending(u64),
    /// Nothing: the caller compresses and records the result.
    Absent,
    /// The slot holds another input with the same hash: the caller compresses and records nothing.
    Collision,
}

enum State {
    Pending(u64),
    Done(Arc<Vec<u8>>),
}

struct Entry {
    head: Vec<[i32; 4]>,
    raw: Arc<Vec<u8>>,
    state: State,
    last: i32,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.raw.len() + self.head.len() * 16 + if let State::Done(c) = &self.state { c.len() } else { 0 }
    }
}

/// Counters of one memo (the tests and the bench read them).
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoStats {
    /// Lookups answered with compressed bytes (a copy of a finished compression).
    pub hits: u64,
    /// Lookups that joined a compression still running.
    pub joined: u64,
    /// Lookups that found nothing (a compression was made).
    pub misses: u64,
    /// Slots taken by another input.
    pub collisions: u64,
    /// The largest number of bytes held at once.
    pub peak_bytes: usize,
}

#[derive(Default)]
pub struct Memo {
    map: HashMap<u64, Entry>,
    /// Running jobs: job key -> slot.
    jobs: HashMap<u64, u64>,
    bytes: usize,
    pub stats: MemoStats,
}

/// The slot of an input: a fast 4-lane hash over the head and the bytes (only an index: [`Memo::lookup`] compares the contents).
pub fn key_of(head: &[[i32; 4]], raw: &[u8]) -> u64 {
    const K: [u64; 4] = [0x9E37_79B9_7F4A_7C15, 0xC2B2_AE3D_27D4_EB4F, 0x1656_67B1_9E37_79F9, 0x27D4_EB2F_1656_67C5];
    let mut h = [0x243F_6A88_85A3_08D3u64, 0x1319_8A2E_0370_7344, 0xA409_3822_299F_31D0, 0x082E_FA98_EC4E_6C89];
    let mut chunks = raw.chunks_exact(32);
    for c in &mut chunks {
        for (i, h) in h.iter_mut().enumerate() {
            let w = u64::from_le_bytes(c[i * 8..i * 8 + 8].try_into().unwrap());
            *h = (*h ^ w).wrapping_mul(K[i]).rotate_left(31);
        }
    }
    for (i, &b) in chunks.remainder().iter().enumerate() {
        h[i & 3] = (h[i & 3] ^ b as u64).wrapping_mul(K[i & 3]).rotate_left(13);
    }
    for (i, v) in head.iter().enumerate() {
        for (j, &x) in v.iter().enumerate() {
            let l = (i + j) & 3;
            h[l] = (h[l] ^ x as u32 as u64).wrapping_mul(K[l]).rotate_left(27);
        }
    }
    let mut out = raw.len() as u64 ^ (head.len() as u64) << 40;
    for (i, h) in h.iter().enumerate() {
        out = (out ^ h).wrapping_mul(K[i]).rotate_left(29);
    }
    out ^ out >> 32
}

impl Memo {
    /// Looks the input up (and marks the entry used at `tick`).
    pub fn lookup(&mut self, key: u64, head: &[[i32; 4]], raw: &Arc<Vec<u8>>, tick: i32) -> Found {
        let Some(e) = self.map.get_mut(&key) else {
            self.stats.misses += 1;
            return Found::Absent;
        };
        if e.head != head || !(Arc::ptr_eq(&e.raw, raw) || *e.raw == **raw) {
            self.stats.collisions += 1;
            return Found::Collision;
        }
        e.last = tick;
        match &e.state {
            State::Done(c) => {
                self.stats.hits += 1;
                Found::Done(c.clone())
            }
            State::Pending(job) => {
                self.stats.joined += 1;
                Found::Pending(*job)
            }
        }
    }

    /// Records an input whose compression runs as `job`.
    pub fn insert_pending(&mut self, key: u64, head: Vec<[i32; 4]>, raw: Arc<Vec<u8>>, job: u64, tick: i32) {
        self.put(key, Entry { head, raw, state: State::Pending(job), last: tick });
        self.jobs.insert(job, key);
    }

    /// Records an input with its compressed bytes.
    pub fn insert_done(&mut self, key: u64, head: Vec<[i32; 4]>, raw: Arc<Vec<u8>>, compressed: Arc<Vec<u8>>, tick: i32) {
        self.put(key, Entry { head, raw, state: State::Done(compressed), last: tick });
    }

    fn put(&mut self, key: u64, e: Entry) {
        self.bytes += e.bytes();
        if let Some(old) = self.map.insert(key, e) {
            self.bytes -= old.bytes();
        }
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.bytes);
    }

    /// Whether an entry waits for job `job`.
    pub fn waits_for(&self, job: u64) -> bool {
        self.jobs.contains_key(&job)
    }

    /// Job `job` finished with `compressed`: its entry (when it is still there) is done.
    pub fn job_done(&mut self, job: u64, compressed: &Arc<Vec<u8>>) {
        let Some(key) = self.jobs.remove(&job) else { return };
        if let Some(e) = self.map.get_mut(&key) {
            if matches!(e.state, State::Pending(j) if j == job) {
                self.bytes -= e.bytes();
                e.state = State::Done(compressed.clone());
                self.bytes += e.bytes();
                self.stats.peak_bytes = self.stats.peak_bytes.max(self.bytes);
            }
        }
    }

    /// Drops the entries unused for [`TTL_TICKS`], then the oldest while over [`CAP_BYTES`]. Called once a tick.
    pub fn sweep(&mut self, tick: i32) {
        if self.map.is_empty() {
            return;
        }
        let mut freed = 0;
        self.map.retain(|_, e| {
            let keep = tick.wrapping_sub(e.last) <= TTL_TICKS;
            if !keep {
                freed += e.bytes();
            }
            keep
        });
        self.bytes -= freed;
        if self.bytes > CAP_BYTES {
            let mut order: Vec<(i32, u64)> = self.map.iter().map(|(&k, e)| (tick.wrapping_sub(e.last), k)).collect();
            order.sort_unstable_by(|a, b| b.0.cmp(&a.0));
            for (_, k) in order {
                if self.bytes <= CAP_BYTES {
                    break;
                }
                if let Some(e) = self.map.remove(&k) {
                    self.bytes -= e.bytes();
                }
            }
        }
        if self.map.is_empty() {
            self.jobs.clear();
        }
    }

    /// Forgets everything (the players left: nothing is left to share with).
    pub fn clear(&mut self) {
        self.map.clear();
        self.jobs.clear();
        self.bytes = 0;
    }

    /// Bytes held now.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Entries held now.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

use crate::Net;
use mc_net::packets::WorldChunks;

/// The head of a bulk chunk packet the compressed data goes with: per chunk (x, z, sections, upper sections), and the light flag last.
pub fn bulk_head(p: &WorldChunks) -> Vec<[i32; 4]> {
    let (Some(x), Some(z), Some(s), Some(u)) = (&p.chunkX, &p.chunkZ, &p.sections, &p.sectionsWithBlockIdsUpper) else { return Vec::new() };
    let mut head: Vec<[i32; 4]> = (0..x.len()).map(|i| [x[i], z[i], s[i], u[i]]).collect();
    head.push([p.light as i32, 0, 0, 0]);
    head
}

impl Net {
    /// The counters of the bulk chunk memo and of the band memo (the perf probe's convoy phase prints them).
    pub fn shared_chunk_stats(&self) -> (MemoStats, MemoStats) {
        (self.chunk_memo.stats, self.band_memo.stats)
    }

    /// Whether compressed chunk data is shared: two players or more (with one nothing is, and the memo stays empty and untouched).
    pub(crate) fn memo_on(&self) -> bool {
        self.shared_chunk_packets && self.players.len() >= 2
    }

    /// Once a tick: the memos let go of what is old, or of everything when there is nobody to share with.
    pub(crate) fn memo_tick(&mut self) {
        if self.chunk_memo.is_empty() && self.band_memo.is_empty() {
            return;
        }
        if !self.memo_on() {
            self.chunk_memo.clear();
            self.band_memo.clear();
            return;
        }
        let tick = self.ticks;
        self.chunk_memo.sweep(tick);
        self.band_memo.sweep(tick);
    }

    /// `data::deflate_into_input_sized(&all)` for the bulk chunk packet `p` of player `idx`, from the memo when another player had the same
    /// bytes (a compression still running on a worker is not joined here: the caller is the inline path).
    pub(crate) fn bulk_compressed_inline(&mut self, p: &WorldChunks, all: Vec<u8>) -> Vec<u8> {
        if !self.memo_on() {
            return crate::data::deflate_into_input_sized(&all);
        }
        let tick = self.ticks;
        let head = bulk_head(p);
        let all = Arc::new(all);
        let key = key_of(&head, &all);
        match self.chunk_memo.lookup(key, &head, &all, tick) {
            Found::Done(c) => (*c).clone(),
            found => {
                let c = crate::data::deflate_into_input_sized(&all);
                if matches!(found, Found::Absent) {
                    self.chunk_memo.insert_done(key, head, all, Arc::new(c.clone()), tick);
                }
                c
            }
        }
    }

    /// `zlib_compress(raw)` for protocol v2 band sections, from the memo when another player was sent the same sections.
    pub(crate) fn band_compressed(&mut self, raw: &[u8]) -> Vec<u8> {
        if !self.memo_on() {
            return mc_core::compression::zlib_compress(raw);
        }
        let tick = self.ticks;
        let raw = Arc::new(raw.to_vec());
        let key = key_of(&[], &raw);
        match self.band_memo.lookup(key, &[], &raw, tick) {
            Found::Done(c) => (*c).clone(),
            found => {
                let c = mc_core::compression::zlib_compress(&raw);
                if matches!(found, Found::Absent) {
                    self.band_memo.insert_done(key, Vec::new(), raw, Arc::new(c.clone()), tick);
                }
                c
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arc(b: &[u8]) -> Arc<Vec<u8>> {
        Arc::new(b.to_vec())
    }

    #[test]
    fn an_input_is_found_by_content_and_head() {
        let mut m = Memo::default();
        let head = vec![[1, 2, 3, 4]];
        let raw = arc(b"some chunk bytes that are long enough to hash in lanes and a bit more");
        let k = key_of(&head, &raw);
        assert!(matches!(m.lookup(k, &head, &raw, 1), Found::Absent));
        m.insert_done(k, head.clone(), raw.clone(), arc(b"zz"), 1);
        assert!(matches!(m.lookup(k, &head, &arc(&raw), 2), Found::Done(c) if *c == b"zz"));
        // another head: the same bytes are another packet
        let other = vec![[1, 2, 3, 5]];
        assert_ne!(key_of(&other, &raw), k);
        assert!(matches!(m.lookup(k, &other, &raw, 2), Found::Collision));
        // one byte differs: another slot
        let mut changed = raw.to_vec();
        changed[40] ^= 1;
        assert_ne!(key_of(&head, &changed), k);
    }

    #[test]
    fn a_running_job_is_joined_and_then_done() {
        let mut m = Memo::default();
        let raw = arc(&[7u8; 100]);
        let k = key_of(&[], &raw);
        m.insert_pending(k, vec![], raw.clone(), 9, 5);
        assert!(matches!(m.lookup(k, &[], &raw, 5), Found::Pending(9)));
        let c = arc(b"packed");
        m.job_done(9, &c);
        assert!(matches!(m.lookup(k, &[], &raw, 6), Found::Done(_)));
        assert_eq!(m.stats.joined, 1);
        assert_eq!(m.stats.hits, 1);
    }

    #[test]
    fn entries_expire_and_the_cap_holds() {
        let mut m = Memo::default();
        for i in 0..4u8 {
            let raw = arc(&vec![i; 1000]);
            m.insert_done(key_of(&[], &raw), vec![], raw, arc(&[1; 100]), i as i32 * 100);
        }
        assert_eq!(m.bytes(), 4 * 1100);
        m.sweep(301);
        // the entries last used at 0 and 100 are older than the TTL (200)
        assert_eq!(m.len(), 2);
        assert_eq!(m.bytes(), 2 * 1100);
        m.sweep(1000);
        assert!(m.is_empty());
        assert_eq!(m.bytes(), 0);
        assert_eq!(m.stats.peak_bytes, 4 * 1100);
    }
}
