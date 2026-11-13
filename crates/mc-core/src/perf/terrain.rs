//! Raw terrain ahead of need: `OverworldGenerator::generate(cx, cz)` (noise, surface, caves, ravines, biome ids) on
//! worker threads.
//!
//! Why it is the same: `generate` is a pure function of the seed, the generator type and the position. It reseeds
//! the generator's `Random` first; its noise buffers are scratch; the carvers reseed per chunk; the biome layers seed
//! per cell. Each worker owns its own `OverworldGenerator::with_config(seed, config)`. The one thing `generate` leaves behind is
//! the generator `Random`'s state, which population shares (a chunk generated in the middle of a population reseeds
//! it: vanilla's cascade behaviour), so a worker's result carries that state and the tick thread copies it into the
//! world's generator when it commits the chunk.
//!
//! The worker also builds the chunk from the block array (`Chunk::from_blocks`, the biome ids, `populateHeightMap`:
//! height map and sky light), which reads nothing but the array (`World::chunk_from_raw`, the same function the
//! inline path calls).
//!
//! What stays on the tick thread, in vanilla order: the structure scans (they reseed `World.random`), `load_order` /
//! `cascades`, inserting the chunk, population. `World::load_chunk` takes a ready result or computes inline; nothing
//! observable depends on which.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use super::pool::Pool;
use crate::gen_config::GenConfig;
use crate::chunk::Chunk;
use crate::overworld::OverworldGenerator;
use mc_jvm::JavaRandom;

/// The terrain pool of one overworld chunk source.
pub struct TerrainPrefetch {
    pool: Pool<(i32, i32), (), (Chunk, JavaRandom)>,
}

/// Chunks held at most (a generated overworld chunk is about 40-60 KiB).
const CAP: usize = 1536;

impl TerrainPrefetch {
    pub fn new(seed: i64, config: std::sync::Arc<GenConfig>, blend: Option<crate::overworld::BlendLink>, has_sky: bool, top: i32, cfg: super::PerfConfig) -> Self {
        let pool = Pool::new(
            "terrain",
            cfg.workers,
            CAP,
            cfg.jitter,
            move || {
                let mut g = OverworldGenerator::with_config(seed, config.clone());
                g.set_top(top);
                g.set_blend(blend.clone());
                g
            },
            move |g: &mut OverworldGenerator, (cx, cz), ()| {
                let raw = g.generate(cx, cz);
                let r = (*g.random).clone();
                let mut c = crate::world::World::chunk_from_raw(&raw, cx, cz, has_sky, false);
                c.gen_blended = g.last_blended();
                (c, r)
            },
        );
        Self { pool }
    }

    /// Queues a chunk's terrain (false if known or the pool is full).
    pub fn request(&mut self, cx: i32, cz: i32) -> bool {
        self.pool.submit((cx, cz), ())
    }

    /// [`TerrainPrefetch::request`] for many chunks under one lock, in order.
    pub fn request_many(&mut self, keys: impl IntoIterator<Item = (i32, i32)>) -> usize {
        self.pool.submit_many(keys.into_iter().map(|k| (k, ())))
    }

    /// Whether the chunk is queued, running or done.
    pub fn knows(&self, cx: i32, cz: i32) -> bool {
        self.pool.knows(&(cx, cz))
    }

    /// The generated chunk and the generator `Random` state after its terrain, if a worker made (or is making) it.
    pub fn take(&mut self, cx: i32, cz: i32) -> Option<(Chunk, JavaRandom)> {
        self.pool.take(&(cx, cz))
    }

    /// A chunk that will not be generated (it loaded from storage).
    pub fn discard(&mut self, cx: i32, cz: i32) {
        self.pool.discard(&(cx, cz));
    }

    /// Drops the oldest unused results beyond `keep`.
    pub fn evict_to(&mut self, keep: usize) -> usize {
        self.pool.evict_to(keep)
    }

    pub fn stats(&self) -> super::pool::PoolStats {
        self.pool.stats
    }

    pub fn sizes(&self) -> (usize, usize, usize) {
        self.pool.sizes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_terrain_and_random_equal_the_inline_generator() {
        let cfg = crate::perf::PerfConfig { enabled: true, workers: 3, jitter: Some(5) };
        use crate::biome_layer::WorldGeneratorType;
        for (seed, ty) in [(3i64, WorldGeneratorType::Default), (-7_123_456_789, WorldGeneratorType::LargeBiomes)] {
            let mut pre = TerrainPrefetch::new(seed, std::sync::Arc::new(GenConfig::vanilla(ty)), None, true, 256, cfg);
            let keys: Vec<(i32, i32)> = (-3..3).flat_map(|x| (-3..3).map(move |z| (x * 7 + 1, z * 5 - 2))).collect();
            for &(x, z) in &keys {
                pre.request(x, z);
            }
            // let the (jittered) workers finish: a take of a job still queued withdraws it
            while pre.sizes().0 + pre.sizes().1 > 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            // the inline generator has been used before (its Random is in some other state), as in a live world
            let mut inline = OverworldGenerator::new(seed, ty);
            inline.generate(100, -100);
            inline.random.next_int();
            let mut from_pool = 0;
            for &(x, z) in &keys {
                let want = inline.generate(x, z);
                let want_seed = inline.random.internal_seed();
                if let Some((c, r)) = pre.take(x, z) {
                    from_pool += 1;
                    let w = crate::world::World::chunk_from_raw(&want, x, z, true, false);
                    assert_eq!(chunk_bytes(&c), chunk_bytes(&w), "chunk {x},{z}");
                    assert_eq!(r.internal_seed(), want_seed, "generator Random after {x},{z}");
                }
            }
            assert!(from_pool > 0);
        }
    }

    /// A world with a high band (WG-D7): the workers' chunks (tall arrays, bands, heights) equal the inline generator's.
    #[test]
    fn tall_worker_chunks_equal_the_inline_generator() {
        let cfg = crate::perf::PerfConfig { enabled: true, workers: 2, jitter: Some(3) };
        let gen = std::sync::Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen);
        let mut pre = TerrainPrefetch::new(43, gen.clone(), None, true, 512, cfg);
        let keys: Vec<(i32, i32)> = (-9..-6).flat_map(|x| (4..7).map(move |z| (x, z))).collect();
        for &(x, z) in &keys {
            pre.request(x, z);
        }
        while pre.sizes().0 + pre.sizes().1 > 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut inline = OverworldGenerator::with_config(43, gen);
        inline.set_top(512);
        let (mut from_pool, mut tall) = (0, 0);
        for &(x, z) in &keys {
            let want = inline.generate(x, z);
            let want_seed = inline.random.internal_seed();
            if let Some((c, r)) = pre.take(x, z) {
                from_pool += 1;
                let w = crate::world::World::chunk_from_raw(&want, x, z, true, false);
                tall += w.ext.as_ref().is_some_and(|e| e.has_content()) as i32;
                assert_eq!(chunk_bytes(&c), chunk_bytes(&w), "chunk {x},{z}");
                assert_eq!(r.internal_seed(), want_seed);
            }
        }
        assert!(from_pool > 0 && tall > 0, "{from_pool} chunks from the pool, {tall} with blocks above 255");
    }

    /// Everything a generated chunk holds: its saved NBT (sections with blocks, metadata, block and sky light;
    /// biomes, height map) plus the fields NBT does not keep.
    fn chunk_bytes(c: &Chunk) -> Vec<u8> {
        let root = c.write_nbt(0, true, &[]);
        let mut out = crate::nbt::write_ref(&mc_jvm::JString::new(), &root).unwrap();
        out.extend(c.precipitation_height.iter().flat_map(|v| v.to_le_bytes()));
        out.extend(c.lowest_height.to_le_bytes());
        out.extend(c.recheck_gap.iter().map(|&b| b as u8));
        out.push(c.recheck_gaps as u8);
        out.extend(c.next_border_light_check.to_le_bytes());
        out
    }
}
