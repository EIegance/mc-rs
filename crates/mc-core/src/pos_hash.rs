//! A fast, deterministic hasher for maps keyed by small integer tuples (chunk positions, block positions).
//!
//! These maps (`World.chunks`, `assumed_loaded`, `entity_sections`, the saved-chunk caches, the tick index, the
//! region cache, `ticks_at`) used std's `RandomState` (SipHash-1-3, a random key per map), so their iteration order
//! was already arbitrary per run: nothing observable can depend on it (it would make every golden flaky). Every
//! iteration over them is order-independent or sorted (PERF.md, round 2). Only lookups get faster: SipHash was
//! 35-40 % of generation's self time.
//!
//! `write_i32` folds each coordinate with a multiply (the first one is the identity), `finish` applies the fmix64
//! finaliser (MurmurHash3), so both hashbrown's bucket bits (low) and its control bits (top 7) are well mixed.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// The hasher; build it through [`PosMap`] / [`PosSet`] (`BuildHasherDefault`).
#[derive(Default, Clone, Copy)]
pub struct PosHasher(u64);

const K: u64 = 0x9E37_79B9_7F4A_7C15;

impl PosHasher {
    #[inline]
    fn mix_in(&mut self, v: u64) {
        self.0 = self.0.wrapping_mul(K) ^ v;
    }
}

impl Hasher for PosHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^= h >> 33;
        h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        h ^= h >> 33;
        h
    }

    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.mix_in(v as u32 as u64);
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.mix_in(v as u64);
    }

    #[inline]
    fn write_i64(&mut self, v: i64) {
        self.mix_in(v as u64);
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.mix_in(v);
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.mix_in(b as u64);
        }
    }
}

pub type PosBuildHasher = BuildHasherDefault<PosHasher>;
/// A `HashMap` keyed by integer positions with [`PosHasher`] (construct with `PosMap::default()`).
pub type PosMap<K, V> = HashMap<K, V, PosBuildHasher>;
/// A `HashSet` of integer positions with [`PosHasher`].
pub type PosSet<K> = HashSet<K, PosBuildHasher>;
/// The chunk map: chunk position -> value.
pub type ChunkMap<V> = PosMap<(i32, i32), V>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn h<T: Hash>(t: T) -> u64 {
        PosBuildHasher::default().hash_one(t)
    }

    #[test]
    fn deterministic_and_distinct_on_a_chunk_square() {
        assert_eq!(h((3, -7)), h((3, -7)));
        let mut seen = std::collections::HashSet::new();
        for x in -200..200 {
            for z in -200..200 {
                assert!(seen.insert(h((x, z))), "collision at {x},{z}");
            }
        }
        // the low 7 bits (a small table's buckets) spread evenly over a square of positions
        let mut buckets = [0u32; 128];
        for x in -32..32 {
            for z in -32..32 {
                buckets[(h((x, z)) & 127) as usize] += 1;
            }
        }
        assert!(buckets.iter().all(|&n| (16..=48).contains(&n)), "{buckets:?}");
    }

    #[test]
    fn a_map_behaves_as_a_map() {
        let mut m: ChunkMap<i32> = ChunkMap::default();
        for i in 0..1000 {
            m.insert((i, -i), i);
        }
        assert_eq!(m.len(), 1000);
        assert_eq!(m.get(&(500, -500)), Some(&500));
        assert!(!m.contains_key(&(500, 500)));
        let mut s: PosSet<(i32, i32, i32)> = PosSet::default();
        s.insert((1, 2, 3));
        assert!(s.contains(&(1, 2, 3)) && !s.contains(&(3, 2, 1)));
    }
}
