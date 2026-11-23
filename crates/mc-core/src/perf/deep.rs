//! The Deep's pristine sections ahead of need: `DeepGenerator::sections` (+ the ruins' block entities) on worker threads.
//!
//! Why it is the same: the deep generator is a pure function of the world's seed, its `deep` config and the bottom (the
//! generator is an `Arc`, shared read-only; its carve memo never changes an output). The tick thread takes a ready result
//! in `World::band_make_ready` at the moment it would have generated the sections inline, and applies it in the same
//! order (sections inserted where nobody stored one, then the ruin tiles). A result made by a generator that is no longer
//! the column's (a pin or a config swap since the submit) is dropped and the sections are made inline.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use super::pool::Pool;
use crate::chunk::Section;
use crate::deep_gen::DeepGenerator;
use crate::structure::ruins::DeepTile;
use std::sync::Arc;

/// What a worker made for one column.
pub struct DeepMade {
    /// The generator that made it (checked against the column's at take time).
    pub gen: Arc<DeepGenerator>,
    pub sections: Vec<(i32, Section)>,
    pub tiles: Vec<DeepTile>,
    /// Worker time spent (ns), for the diagnostics.
    pub nanos: u64,
}

impl DeepMade {
    /// Whether `gen` would make exactly this (same seed, bottom and `deep` section).
    pub fn is_from(&self, gen: &DeepGenerator) -> bool {
        self.gen.seed() == gen.seed() && self.gen.bottom() == gen.bottom() && self.gen.config() == gen.config()
    }
}

/// The Deep pool of one world.
pub struct DeepPrefetch {
    pool: Pool<(i32, i32), (Arc<DeepGenerator>, bool), DeepMade>,
}

/// Columns held at most (a column's Deep is up to 8 sections of ~4 KiB).
const CAP: usize = 256;

impl DeepPrefetch {
    pub fn new(cfg: super::PerfConfig) -> Self {
        let pool = Pool::new(
            "deep",
            cfg.workers.min(4),
            CAP,
            cfg.jitter,
            || (),
            |_: &mut (), (cx, cz), (gen, has_sky): (Arc<DeepGenerator>, bool)| {
                let t = std::time::Instant::now();
                let sections = gen.sections(cx, cz, has_sky);
                let tiles = gen.ruin_tiles(cx, cz);
                DeepMade { gen, sections, tiles, nanos: t.elapsed().as_nanos() as u64 }
            },
        );
        Self { pool }
    }

    /// Queues a column's Deep (false if known or the pool is full).
    pub fn request(&mut self, cx: i32, cz: i32, gen: Arc<DeepGenerator>, has_sky: bool) -> bool {
        self.pool.submit((cx, cz), (gen, has_sky))
    }

    /// The column's result, if a worker made (or is making) it; a job still queued is withdrawn (`None`: the caller generates inline).
    pub fn take(&mut self, cx: i32, cz: i32) -> Option<DeepMade> {
        self.pool.take(&(cx, cz))
    }

    /// Drops the oldest unused results beyond `keep`.
    pub fn evict_to(&mut self, keep: usize) -> usize {
        self.pool.evict_to(keep)
    }

    /// Jobs queued, running, results held.
    pub fn sizes(&self) -> (usize, usize, usize) {
        self.pool.sizes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_worldgen_config::DeepConfig;

    /// A worker's column equals the inline one: same sections (blocks, metadata) and the same ruin tiles.
    #[test]
    fn worker_deep_columns_equal_the_inline_generator() {
        let cfg = super::super::PerfConfig { enabled: true, workers: 3, jitter: Some(9) };
        let gen = Arc::new(DeepGenerator::new(12345, &DeepConfig::default(), -128));
        let mut pre = DeepPrefetch::new(cfg);
        let keys: Vec<(i32, i32)> = (-3..3).flat_map(|x| (-3..3).map(move |z| (x * 5 + 2, z * 3 - 1))).collect();
        for &(x, z) in &keys {
            assert!(pre.request(x, z, gen.clone(), true));
        }
        // a key asked for twice is not queued twice
        assert!(!pre.request(keys[0].0, keys[0].1, gen.clone(), true));
        while pre.sizes().0 + pre.sizes().1 > 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut from_pool = 0;
        for &(x, z) in &keys {
            let Some(made) = pre.take(x, z) else { continue };
            from_pool += 1;
            assert!(made.is_from(&gen));
            let want = gen.sections(x, z, true);
            assert_eq!(made.sections.len(), want.len(), "column {x},{z}");
            for ((sa, a), (sb, b)) in made.sections.iter().zip(&want) {
                assert_eq!(sa, sb);
                assert!(a.blocks == b.blocks && a.add == b.add, "column {x},{z} section {sa}");
            }
            let tiles = gen.ruin_tiles(x, z);
            assert_eq!(made.tiles.len(), tiles.len());
            for (a, b) in made.tiles.iter().zip(&tiles) {
                assert!((a.x, a.y, a.z, &a.nbt, &a.loot) == (b.x, b.y, b.z, &b.nbt, &b.loot));
            }
        }
        assert!(from_pool > 0);
        // an unknown key gives nothing
        assert!(pre.take(1000, 1000).is_none());
    }

    /// A result of another config is recognised as not the column's.
    #[test]
    fn a_result_of_another_generator_is_not_used() {
        let a = DeepGenerator::new(1, &DeepConfig::default(), -128);
        let cfg2 = DeepConfig { enabled: !DeepConfig::default().enabled, ..DeepConfig::default() };
        let b = DeepGenerator::new(1, &cfg2, -128);
        let c = DeepGenerator::new(2, &DeepConfig::default(), -128);
        let d = DeepGenerator::new(1, &DeepConfig::default(), -64);
        let made = DeepMade { gen: Arc::new(a.clone()), sections: Vec::new(), tiles: Vec::new(), nanos: 0 };
        assert!(made.is_from(&a));
        assert!(!made.is_from(&b) && !made.is_from(&c) && !made.is_from(&d));
    }
}
