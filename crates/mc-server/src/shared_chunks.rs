//! SHARED-CHUNK-PACKETS (server performance, no setting: the bytes on the wire are today's): the zlib compression of chunk data is a pure
//! function of the bytes it is given, and two players that load the same area are given the same bytes. A [`Shared`] memo keeps what the
//! compression made for a short while, keyed by the exact input, so the second player (and the third ...) to be sent the same data - in the same
//! tick or a few ticks later - gets the first one's compressed bytes instead of a second deflate.
//!
//! The memo is asked where the compression runs: on the compression workers (the bulk chunk packet, `deferred.rs`; hashing and comparing
//! the input stays off the tick thread) or inline (protocol v2 band sections). A job that finds the same input being compressed by another worker waits
//! for it (one deflate of it, whoever asks first).
//!
//! Nothing here needs an invalidation: the key IS the content. A block, light or biome change makes the bytes different, so they hash to
//! another entry. The input itself is not kept (a copy of every chunk packet, 5 times the compressed bytes, made the allocator churn and cost the
//! tick thread more than the memo saved): an entry holds the compressed bytes and two 64-bit hashes of the input, keyed with a seed made at
//! start-up (so nobody can build chunk contents that collide); a slot whose second hash differs is a plain compression, never a wrong
//! packet. The entries are bounded: they leave [`TTL_TICKS`] after their last use and the memo never holds more than [`CAP_BYTES`] (oldest first).
//! With fewer than two players on the server nothing can be shared and the memo is not asked at all (no hashing, no copies).

use crate::Net;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

/// An entry leaves the memo this many ticks after it was last used (10 s: the players that share a load are at it together).
pub const TTL_TICKS: i32 = 200;
/// The most input + output bytes the memo holds.
pub const CAP_BYTES: usize = 48 << 20;

enum Slot {
    /// Some thread is compressing this input.
    Busy,
    Done { check: u64, packed: Arc<Vec<u8>>, last: i32 },
}

impl Slot {
    fn bytes(&self) -> usize {
        match self {
            Slot::Busy => 0,
            Slot::Done { packed, .. } => packed.len(),
        }
    }
}

/// Counters of one memo (the tests and the bench read them).
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoStats {
    /// Inputs answered with compressed bytes made for an earlier (or a running) request of the same input.
    pub hits: u64,
    /// Inputs compressed (nothing for them yet).
    pub misses: u64,
    /// Inputs that found another input in their slot (compressed without the memo).
    pub collisions: u64,
    /// The largest number of bytes held at once.
    pub peak_bytes: usize,
}

#[derive(Default)]
struct Inner {
    map: HashMap<u64, Slot>,
    bytes: usize,
    stats: MemoStats,
}

/// The memo (see the module). Shared between the tick thread and the compression workers.
#[derive(Default)]
pub struct Shared {
    inner: Mutex<Inner>,
    ready: Condvar,
    /// The server tick (set once a tick by the tick thread): the time of the entries.
    tick: AtomicI32,
}

/// The seeds of the two hashes (random per process).
fn seeds() -> &'static [u64; 8] {
    static SEEDS: OnceLock<[u64; 8]> = OnceLock::new();
    SEEDS.get_or_init(|| {
        use std::hash::BuildHasher;
        let state = std::collections::hash_map::RandomState::new();
        std::array::from_fn(|i| state.hash_one(i as u64 + 1))
    })
}

/// The slot of an input and its check value: two fast 4-lane hashes of the bytes (different mixing, independent seeds).
pub fn key_of(raw: &[u8]) -> (u64, u64) {
    const K1: [u64; 4] = [0x9E37_79B9_7F4A_7C15, 0xC2B2_AE3D_27D4_EB4F, 0x1656_67B1_9E37_79F9, 0x27D4_EB2F_1656_67C5];
    const K2: [u64; 4] = [0xFF51_AFD7_ED55_8CCD, 0xC4CE_B9FE_1A85_EC53, 0xD6E8_FEB8_6659_FD93, 0xA076_1D64_78BD_642F];
    let s = seeds();
    let mut h1: [u64; 4] = [s[0], s[1], s[2], s[3]];
    let mut h2: [u64; 4] = [s[4], s[5], s[6], s[7]];
    let (blocks, rest) = raw.as_chunks::<32>();
    for c in blocks {
        for i in 0..4 {
            let w = u64::from_le_bytes(c[i * 8..i * 8 + 8].try_into().unwrap());
            h1[i] = (h1[i] ^ w).wrapping_mul(K1[i]).rotate_left(31);
            let x = (h2[i] ^ w.rotate_left(17)).wrapping_mul(K2[i]);
            h2[i] = x ^ x >> 32;
        }
    }
    for (i, &b) in rest.iter().enumerate() {
        h1[i & 3] = (h1[i & 3] ^ b as u64).wrapping_mul(K1[i & 3]).rotate_left(13);
        h2[i & 3] = (h2[i & 3] ^ (b as u64) << 8).wrapping_mul(K2[i & 3]).rotate_left(21);
    }
    let (mut a, mut b) = (raw.len() as u64, !(raw.len() as u64));
    for i in 0..4 {
        a = (a ^ h1[i]).wrapping_mul(K1[i]).rotate_left(29);
        b = (b ^ h2[i]).wrapping_mul(K2[i]).rotate_left(23);
    }
    (a ^ a >> 32, b ^ b >> 29)
}

/// Takes a slot that is being compressed back out when its compressor panics (the waiters then compress it themselves).
struct BusyGuard<'a> {
    memo: &'a Shared,
    key: u64,
    armed: bool,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut g = self.memo.lock();
            if matches!(g.map.get(&self.key), Some(Slot::Busy)) {
                g.map.remove(&self.key);
            }
            drop(g);
            self.memo.ready.notify_all();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server tick the entries are dated with.
    pub fn set_tick(&self, tick: i32) {
        self.tick.store(tick, Ordering::Relaxed);
    }

    /// `f(raw)`, the compressed bytes of `raw`: the memo's when this exact input was compressed before (or is being compressed now: this
    /// call waits for it), otherwise made by `f` and kept.
    pub fn compress(&self, raw: &[u8], f: impl FnOnce(&[u8]) -> Vec<u8>) -> Arc<Vec<u8>> {
        let (key, check) = key_of(raw);
        let mut g = self.lock();
        loop {
            match g.map.get_mut(&key) {
                None => {
                    g.map.insert(key, Slot::Busy);
                    break;
                }
                Some(Slot::Busy) => g = self.ready.wait(g).unwrap_or_else(PoisonError::into_inner),
                Some(Slot::Done { check: have, packed, last }) => {
                    if *have == check {
                        *last = self.tick.load(Ordering::Relaxed);
                        let packed = packed.clone();
                        g.stats.hits += 1;
                        return packed;
                    }
                    g.stats.collisions += 1;
                    drop(g);
                    return Arc::new(f(raw));
                }
            }
        }
        drop(g);
        let mut guard = BusyGuard { memo: self, key, armed: true };
        let packed = Arc::new(f(raw));
        let now = self.tick.load(Ordering::Relaxed);
        let mut g = self.lock();
        let slot = Slot::Done { check, packed: packed.clone(), last: now };
        g.bytes += slot.bytes();
        g.map.insert(key, slot);
        g.stats.misses += 1;
        g.stats.peak_bytes = g.stats.peak_bytes.max(g.bytes);
        Self::trim(&mut g, now);
        guard.armed = false;
        drop(g);
        self.ready.notify_all();
        packed
    }

    /// Drops the oldest finished entries while over [`CAP_BYTES`].
    fn trim(g: &mut Inner, now: i32) {
        if g.bytes <= CAP_BYTES {
            return;
        }
        let mut order: Vec<(i32, u64)> = g
            .map
            .iter()
            .filter_map(|(&k, s)| if let Slot::Done { last, .. } = s { Some((now.wrapping_sub(*last), k)) } else { None })
            .collect();
        order.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        for (_, k) in order {
            if g.bytes <= CAP_BYTES {
                break;
            }
            if let Some(s) = g.map.remove(&k) {
                g.bytes -= s.bytes();
            }
        }
    }

    /// Drops the entries unused for [`TTL_TICKS`] and moves the memo's clock on. Called once a tick by the tick thread.
    pub fn sweep(&self, tick: i32) {
        self.set_tick(tick);
        let mut g = self.lock();
        if g.map.is_empty() {
            return;
        }
        let mut freed = 0;
        g.map.retain(|_, s| {
            let keep = match s {
                Slot::Busy => true,
                Slot::Done { last, .. } => tick.wrapping_sub(*last) <= TTL_TICKS,
            };
            if !keep {
                freed += s.bytes();
            }
            keep
        });
        g.bytes -= freed;
    }

    /// Forgets everything finished (the players left: nothing is left to share with).
    pub fn clear(&self) {
        let mut g = self.lock();
        g.map.retain(|_, s| matches!(s, Slot::Busy));
        g.bytes = 0;
    }

    /// The counters.
    pub fn stats(&self) -> MemoStats {
        self.lock().stats
    }

    /// Bytes held now.
    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Entries held now (finished or running).
    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().map.is_empty()
    }
}

impl Net {
    /// The counters of the bulk chunk memo and of the band memo (the perf probe's convoy phase prints them).
    pub fn shared_chunk_stats(&self) -> (MemoStats, MemoStats) {
        (self.chunk_memo.stats(), self.band_memo.stats())
    }

    /// ZSTD-WIRE: whether player `idx` is sent zstd chunk data (it registered `MCRS|Zstd`, and the server has zstd on: `MC_CHUNK_CODEC=zlib` switches it off).
    pub(crate) fn wire_zstd(&self, idx: usize) -> bool {
        self.zstd_wire_on && self.players[idx].zstd_wire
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
        self.chunk_memo.sweep(self.ticks);
        self.band_memo.sweep(self.ticks);
    }

    /// `data::deflate_into_input_sized(&all)` for the bulk chunk packet of a player, from the memo when another player had the same bytes.
    pub(crate) fn bulk_compressed_inline(&mut self, idx: usize, all: Vec<u8>) -> Vec<u8> {
        // (ZSTD-WIRE: a player that registered `MCRS|Zstd` gets a zstd frame, never through the memo)
        if self.wire_zstd(idx) {
            return crate::data::compress_wire(&all, true);
        }
        if !self.memo_on() {
            return crate::data::deflate_into_input_sized(&all);
        }
        self.chunk_memo.set_tick(self.ticks);
        (*self.chunk_memo.compress(&all, crate::data::deflate_into_input_sized)).clone()
    }

    /// `zlib_compress(raw)` for protocol v2 band sections, from the memo when another player was sent the same sections.
    pub(crate) fn band_compressed(&mut self, idx: usize, raw: &[u8]) -> Vec<u8> {
        if self.wire_zstd(idx) {
            return mc_core::compression::zstd_compress(raw, mc_core::compression::ZSTD_WIRE_LEVEL);
        }
        if !self.memo_on() {
            return mc_core::compression::zlib_compress(raw);
        }
        self.band_memo.set_tick(self.ticks);
        (*self.band_memo.compress(raw, mc_core::compression::zlib_compress)).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn an_input_is_compressed_once_and_found_by_content() {
        let m = Shared::default();
        let raw = b"some chunk bytes that are long enough to hash in lanes and a bit more".to_vec();
        let calls = AtomicUsize::new(0);
        let f = |b: &[u8]| {
            calls.fetch_add(1, Ordering::SeqCst);
            b.iter().rev().copied().collect()
        };
        let a = m.compress(&raw, f);
        // a copy of the same bytes is the same entry
        let b = m.compress(&raw.clone(), f);
        assert_eq!(a, b);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // one byte differs (in the lanes, and in the tail): another entry, another compression
        for at in [40, raw.len() - 1] {
            let mut changed = raw.clone();
            changed[at] ^= 1;
            assert_ne!(key_of(&changed), key_of(&raw));
            let c = m.compress(&changed, f);
            assert_ne!(a, c);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        let s = m.stats();
        assert_eq!((s.hits, s.misses, s.collisions), (1, 3, 0));
        // the same bytes at another length hash apart too
        assert_ne!(key_of(&raw[..64]), key_of(&raw[..65]));
    }

    #[test]
    fn a_slot_taken_by_another_input_is_a_plain_compression() {
        let m = Shared::default();
        let (a, b) = (vec![1u8; 64], vec![2u8; 64]);
        m.compress(&a, |x| x.to_vec());
        // plant b's slot on a's entry with a's check value: what a collision of the first hash looks like
        {
            let mut g = m.lock();
            let slot = g.map.remove(&key_of(&a).0).unwrap();
            g.map.insert(key_of(&b).0, slot);
        }
        let out = m.compress(&b, |x| x.iter().map(|v| v + 1).collect());
        assert_eq!(*out, vec![3u8; 64], "b was compressed itself, not served a's bytes");
        assert_eq!(m.stats().collisions, 1);
    }

    #[test]
    fn threads_asking_for_the_same_input_share_one_compression() {
        let m = Arc::new(Shared::default());
        let raw = Arc::new((0..5000u32).map(|i| (i * 7) as u8).collect::<Vec<u8>>());
        let calls = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (m, raw, calls) = (m.clone(), raw.clone(), calls.clone());
                std::thread::spawn(move || {
                    m.compress(&raw, |b| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        b.to_vec()
                    })
                })
            })
            .collect();
        for t in threads {
            assert_eq!(*t.join().unwrap(), *raw);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!((m.stats().hits, m.stats().misses), (7, 1));
    }

    #[test]
    fn a_compressor_that_panics_leaves_no_stuck_slot() {
        let m = Arc::new(Shared::default());
        let raw = vec![9u8; 100];
        let (m2, raw2) = (m.clone(), raw.clone());
        let r = std::thread::spawn(move || m2.compress(&raw2, |_| panic!("deflate failed"))).join();
        assert!(r.is_err());
        assert!(m.is_empty());
        assert_eq!(*m.compress(&raw, |b| b.to_vec()), raw);
    }

    #[test]
    fn entries_expire_and_the_bytes_add_up() {
        let m = Shared::default();
        for i in 0..4u8 {
            m.set_tick(i as i32 * 100);
            m.compress(&vec![i; 1000], |_| vec![1; 100]);
        }
        assert_eq!(m.bytes(), 4 * 100);
        // the entries last used at 0 and 100 are older than the TTL (200) at tick 301
        m.sweep(301);
        assert_eq!(m.len(), 2);
        assert_eq!(m.bytes(), 2 * 100);
        m.sweep(1000);
        assert!(m.is_empty());
        assert_eq!(m.bytes(), 0);
        assert_eq!(m.stats().peak_bytes, 4 * 100);
    }

    #[test]
    fn the_cap_drops_the_oldest_first() {
        let m = Shared::default();
        let out = CAP_BYTES / 3 + 1;
        for i in 0..3u8 {
            m.set_tick(i as i32);
            m.compress(&[i; 100], |_| vec![i; out]);
        }
        assert!(m.bytes() <= CAP_BYTES, "{} over the cap", m.bytes());
        assert_eq!(m.len(), 2, "the oldest went");
        let calls = AtomicUsize::new(0);
        let count = |_: &[u8]| {
            calls.fetch_add(1, Ordering::SeqCst);
            Vec::new()
        };
        m.compress(&[2u8; 100], count);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "the newest stays");
        m.compress(&[0u8; 100], count);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the oldest was dropped");
    }
}
