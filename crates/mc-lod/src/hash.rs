//! A small Fx-style hasher for the maps keyed by [`Node`](crate::select::Node) and [`SectionKey`](crate::SectionKey) (a few integers): the frame thread's
//! per-tick lookups (resident, ready, wanted) were SipHash with a random key. Iteration order of these maps was arbitrary per run already, so nothing may depend
//! on it; only the lookups get cheaper.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default, Clone, Copy)]
pub struct FxHasher(u64);

const K: u64 = 0x517c_c1b7_2722_0a95;

impl FxHasher {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        // (the multiply leaves the entropy in the high bits: fold them down, hashbrown takes the bucket from the low bits and 7 control bits from the top)
        self.0 ^ (self.0 >> 32)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(u64::from(b));
        }
    }
    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(u64::from(v));
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(u64::from(v));
    }
    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.add(u64::from(v as u32));
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
}

pub type FxBuild = BuildHasherDefault<FxHasher>;
/// A `HashMap` with [`FxHasher`] (construct with `FxMap::default()`).
pub type FxMap<K, V> = HashMap<K, V, FxBuild>;
/// A `HashSet` with [`FxHasher`].
pub type FxSet<K> = HashSet<K, FxBuild>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_behaves_like_a_map_and_spreads_neighbouring_keys() {
        let mut m: FxMap<(i32, i32), u32> = FxMap::default();
        for x in -50..50 {
            for z in -50..50 {
                m.insert((x, z), (x * 1000 + z) as u32);
            }
        }
        assert_eq!(m.len(), 10_000);
        assert!(m.iter().all(|(&(x, z), &v)| v == (x * 1000 + z) as u32));
        // the low bits (the bucket) differ between neighbours
        let low: FxSet<u64> = (0..64)
            .map(|x| {
                let mut h = FxHasher::default();
                h.write_i32(x);
                h.write_i32(7);
                h.finish() & 63
            })
            .collect();
        assert!(low.len() > 30, "{} distinct buckets of 64", low.len());
    }
}
