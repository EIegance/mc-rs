//! The b1.7.3 terrain generator (WG-BETA-1, PRESETS-2.md section 3.8): noise, climate, the 5 x 17 x 5 density grid, surface, caves and the
//! population step, with the exact `java.util.Random` draw order of the original (spec: `docs/extensions/worldgen/BETA173.md`). It owns
//! its own randoms and is never reached by a vanilla config. The result is 128 blocks tall (the original's height) in our chunk format.
//!
//! * [`BetaGenerator::generate`] = `OverworldChunkGenerator.getChunk` up to the block array and the climate.
//! * [`populate`] = `populateChunk` on a [`world::BWorld`], a model of the b1.7.3 world.
//! * `world/beta_pop.rs` runs a populate for a chunk of the 1.6.4 [`crate::world::World`] (copy the 2 x 2 chunks, populate, write back the changes).
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

pub mod caves;
pub mod climate;
pub mod features;
pub mod noise;
pub mod populate;
pub mod region;
pub mod terrain;
pub mod world;

#[cfg(test)]
mod tests;

pub use climate::BetaBiome;
pub use populate::populate;

/// The raw chunk of the generator and what it knows about its columns.
pub struct BetaRaw {
    /// 128 high, `(x * 16 + z) * 128 + y`
    pub blocks: Vec<u8>,
    /// `x * 16 + z`
    pub biomes: Vec<BetaBiome>,
    pub temperatures: Vec<f64>,
    pub downfalls: Vec<f64>,
}

/// `OverworldChunkGenerator` + `BiomeSource` of one world seed.
pub struct BetaGenerator {
    pub seed: i64,
    pub terrain: terrain::Terrain,
    pub climate: climate::BiomeSource,
    caves: caves::Caves,
}

impl BetaGenerator {
    pub fn new(seed: i64) -> BetaGenerator {
        BetaGenerator { seed, terrain: terrain::Terrain::new(seed), climate: climate::BiomeSource::new(seed), caves: caves::Caves::new(seed) }
    }

    /// `getChunk(cx, cz)` without the caves (the distant terrain's sampler: the surface a far player sees, no tunnels).
    pub fn generate_surface(&self, cx: i32, cz: i32) -> BetaRaw {
        let c = self.climate.get_biomes(cx * 16, cz * 16, 16, 16);
        let blocks = self.terrain.build(cx, cz, &c);
        BetaRaw { blocks, biomes: c.biomes, temperatures: c.temperatures, downfalls: c.downfalls }
    }

    /// `getChunk(cx, cz)`: terrain, surface, caves.
    pub fn generate(&self, cx: i32, cz: i32) -> BetaRaw {
        let c = self.climate.get_biomes(cx * 16, cz * 16, 16, 16);
        let mut blocks = self.terrain.build(cx, cz, &c);
        self.caves.place(cx, cz, &mut blocks);
        BetaRaw { blocks, biomes: c.biomes, temperatures: c.temperatures, downfalls: c.downfalls }
    }
}
