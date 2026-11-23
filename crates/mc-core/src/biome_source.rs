//! `net.minecraft.world.biome.source.BiomeSource` (overworld), bug-for-bug.
//!
//! `BiomeCache` only memoizes `getBiomes(chunk origin, 16, 16)`; layer results are independent of the queried window
//! (see D22), so lookups compute the same values directly. Cache expiry (wall-clock based) never changes a value.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use crate::biome::{Biome, CustomBiomes};
use crate::biome_layer::{Layer, WorldGeneratorType};
use mc_jvm::JavaRandom;

pub struct BiomeSource {
    /// `Layer.init(...)[0]`: biome ids at 1/4 resolution (`noiseBiomes`). Not made for a `FixedBiomeSource`.
    noise_biomes: Option<Layer>,
    /// `Layer.init(...)[1]`: the Voronoi-zoomed layer at block resolution (`biomes`).
    biomes: Option<Layer>,
    /// `FixedBiomeSource(biome, temperature, downfall)`: the one biome everywhere (superflat worlds).
    fixed: Option<(i32, f32, f32)>,
    /// The custom surface biomes of the config the layers were built from (WG-F1); empty for vanilla.
    custom: CustomBiomes,
    /// `BiomeCache`: the 16 x 16 block areas `get_biome` read, direct-mapped by chunk. Structure starts are re-tested for every chunk
    /// load in reach, and a candidate that passes the cheap test reads its biome each time. The layers are window-independent (D22), so
    /// a cached area is what a fresh `get_area` gives. Empty until the first lookup (a source that never asks costs nothing).
    area_cache: Vec<Option<AreaSlot>>,
}

/// One cached 16 x 16 area of the block-resolution layer: the chunk it is at and its ids (`x | z << 4`).
struct AreaSlot {
    cx: i32,
    cz: i32,
    ids: Box<[i32]>,
}

/// Slots of the area cache (a power of two: the slot is the top bits of a chunk hash).
const AREA_SLOTS: usize = 64;

/// `BiomeSource.biomesForSpawnPoint`, in insertion order.
pub const SPAWN_BIOMES: [i32; 7] = {
    use crate::biome_layer::biome::*;
    [FOREST, PLAINS, TAIGA, TAIGA_HILLS, FOREST_HILLS, JUNGLE, JUNGLE_HILLS]
};

impl BiomeSource {
    pub fn new(seed: i64, generator_type: WorldGeneratorType) -> Self {
        Self::with_config(seed, &crate::gen_config::LayerConfig::vanilla(generator_type))
    }

    /// The layer stack with the numbers of a config (`LayerConfig::vanilla(type)` is [`BiomeSource::new`]).
    pub fn with_config(seed: i64, layers: &crate::gen_config::LayerConfig) -> Self {
        let (noise_biomes, biomes) = Layer::init_config(seed, layers);
        Self { noise_biomes: Some(noise_biomes), biomes: Some(biomes), fixed: None, custom: CustomBiomes::default(), area_cache: Vec::new() }
    }

    /// [`Self::with_config`] for a whole config: the layers can also name the config's custom surface biomes (WG-F1), which `get_biome` and the
    /// climate readers then resolve.
    pub fn with_gen_config(seed: i64, cfg: &crate::gen_config::GenConfig) -> Self {
        let mut s = Self::with_config(seed, &cfg.layers);
        s.custom = CustomBiomes::from_config(cfg);
        s
    }

    /// `Biome.BY_ID[id]` for an id this source's layers made (a custom surface biome when the id is one).
    #[inline]
    pub fn biome(&self, id: i32) -> &'static Biome {
        self.custom.get(id)
    }

    /// The custom surface biomes of this source.
    pub fn custom_biomes(&self) -> &CustomBiomes {
        &self.custom
    }

    /// `new FixedBiomeSource(Biome.BY_ID[biome], temperature, downfall)` (a biome id without a `Biome` is the original's
    /// NullPointerException / ArrayIndexOutOfBoundsException, when the first chunk is made).
    pub fn fixed(biome: i32, temperature: f32, downfall: f32) -> Self {
        assert!(Biome::by_id(biome).is_some(), "NullPointerException: no biome with id {biome} (a superflat world's biome)");
        Self { noise_biomes: None, biomes: None, fixed: Some((biome, temperature, downfall)), custom: CustomBiomes::default(), area_cache: Vec::new() }
    }

    /// Whether this is a `FixedBiomeSource`.
    pub fn is_fixed(&self) -> bool {
        self.fixed.is_some()
    }

    /// `getBiome(x, z)` (through `BiomeCache`).
    pub fn get_biome(&mut self, x: i32, z: i32) -> &'static Biome {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        if let Some((id, _, _)) = self.fixed {
            return Biome::get(id);
        }
        let (cx, cz) = (x >> 4, z >> 4);
        let slot = ((cx as u32).wrapping_mul(0x9E37_79B1) ^ (cz as u32).wrapping_mul(0x85EB_CA6B)) >> 26;
        let slot = slot as usize % AREA_SLOTS;
        if self.area_cache.is_empty() {
            self.area_cache.resize_with(AREA_SLOTS, || None);
        }
        let i = ((x & 15) | (z & 15) << 4) as usize;
        if let Some(s) = &self.area_cache[slot] {
            if s.cx == cx && s.cz == cz {
                return self.custom.get(s.ids[i]);
            }
        }
        let ids = self.biomes.as_mut().expect("layers").get_area(x & !15, z & !15, 16, 16).into_boxed_slice();
        let id = ids[i];
        self.area_cache[slot] = Some(AreaSlot { cx, cz, ids });
        self.custom.get(id)
    }

    /// `getDownfalls`: `scaledDownfall / 65536`, capped at 1.
    pub fn get_downfalls(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<f32> {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        if let Some((_, _, downfall)) = self.fixed {
            return vec![downfall; (sx as usize).wrapping_mul(sz as usize)];
        }
        let custom = &self.custom;
        self.biomes.as_mut().expect("layers").get_area(x, z, sx, sz).iter().map(|&i| (custom.get(i).scaled_downfall() as f32 / 65536.0f32).min_java(1.0)).collect()
    }

    /// `getTemperatures`: `scaledTemperature / 65536`, capped at 1.
    pub fn get_temperatures(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<f32> {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        if let Some((_, temperature, _)) = self.fixed {
            return vec![temperature; (sx as usize).wrapping_mul(sz as usize)];
        }
        let custom = &self.custom;
        self.biomes
            .as_mut()
            .expect("layers")
            .get_area(x, z, sx, sz)
            .iter()
            .map(|&i| (custom.get(i).scaled_temperature() as f32 / 65536.0f32).min_java(1.0))
            .collect()
    }

    /// `getNoiseBiomes(x, z, sx, sz)` (1/4 resolution coordinates).
    pub fn get_noise_biomes(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        if let Some((id, _, _)) = self.fixed {
            return vec![id; (sx as usize).wrapping_mul(sz as usize)];
        }
        self.noise_biomes.as_mut().expect("layers").get_area(x, z, sx, sz)
    }

    /// `get_biomes(x, z, 1, 1)[0]` for the block `(x, z)`, from a window of noise-biome cells already fetched (`window`: `stride` cells per row, the first one
    /// the cell `(win_x, win_z)`; a `get_noise_biomes` result). The block's value is the Voronoi step over the four cells round it, which the window must hold
    /// (the cells `(x - 2) >> 2 ..= ((x - 2) >> 2) + 1`, likewise in z). `None` when it does not, and for the sources that are not the plain Voronoi
    /// over the noise-biome layer (a fixed source, a config with a Beta region): ask [`get_biomes`](Self::get_biomes) then.
    pub fn block_biome_in(&mut self, window: &[i32], win_x: i32, win_z: i32, stride: i32, x: i32, z: i32) -> Option<i32> {
        let layer = self.biomes.as_mut()?;
        layer.voronoi_block(x, z, &|cx, cz| {
            let (dx, dz) = (cx.wrapping_sub(win_x), cz.wrapping_sub(win_z));
            if dx < 0 || dz < 0 || dx >= stride {
                return None;
            }
            window.get((dx as i64 + dz as i64 * stride as i64) as usize).copied()
        })
    }

    /// `getBiomes(x, z, sx, sz[, useCache])` (block coordinates); the cache gives the same ids.
    pub fn get_biomes(&mut self, x: i32, z: i32, sx: i32, sz: i32) -> Vec<i32> {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        if let Some((id, _, _)) = self.fixed {
            return vec![id; (sx as usize).wrapping_mul(sz as usize)];
        }
        self.biomes.as_mut().expect("layers").get_area(x, z, sx, sz)
    }

    fn noise_area(&mut self, x: i32, z: i32, range: i32) -> (i32, i32, i32, Vec<i32>) {
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Biomes);
        let x0 = x.wrapping_sub(range) >> 2;
        let z0 = z.wrapping_sub(range) >> 2;
        let x1 = x.wrapping_add(range) >> 2;
        let z1 = z.wrapping_add(range) >> 2;
        let w = x1.wrapping_sub(x0).wrapping_add(1);
        let h = z1.wrapping_sub(z0).wrapping_add(1);
        (x0, z0, w, self.noise_biomes.as_mut().expect("layers").get_area(x0, z0, w, h))
    }

    /// `isBiomeWithin(x, z, range, biomes)`: every 1/4-resolution cell in range is in `allowed` (ids).
    pub fn is_biome_within(&mut self, x: i32, z: i32, range: i32, allowed: &[i32]) -> bool {
        if let Some((id, _, _)) = self.fixed {
            return allowed.contains(&id);
        }
        let (_, _, _, ids) = self.noise_area(x, z, range);
        ids.iter().all(|i| allowed.contains(i))
    }

    /// `findBiome(x, z, range, biomes, random)`: a uniformly chosen matching cell (reservoir sampling with
    /// `random.nextInt(n + 1)`, not called for the first match), as block coordinates `(x, z)`.
    pub fn find_biome(
        &mut self,
        x: i32,
        z: i32,
        range: i32,
        allowed: &[i32],
        random: &JavaRandom,
    ) -> Option<(i32, i32)> {
        if let Some((id, _, _)) = self.fixed {
            // FixedBiomeSource.findBiome: a random position in the range (x first), or null
            return if allowed.contains(&id) {
                let bx = x.wrapping_sub(range).wrapping_add(random.next_int_bounded(range.wrapping_mul(2).wrapping_add(1)));
                let bz = z.wrapping_sub(range).wrapping_add(random.next_int_bounded(range.wrapping_mul(2).wrapping_add(1)));
                Some((bx, bz))
            } else {
                None
            };
        }
        let (x0, z0, w, ids) = self.noise_area(x, z, range);
        let mut found = None;
        let mut count = 0;
        for (k, id) in ids.iter().enumerate() {
            let k = k as i32;
            let bx = x0.wrapping_add(k % w) << 2;
            let bz = z0.wrapping_add(k / w) << 2;
            if allowed.contains(id) && (found.is_none() || random.next_int_bounded(count + 1) == 0) {
                found = Some((bx, bz));
                count += 1;
            }
        }
        found
    }
}

/// `if (v > 1.0F) v = 1.0F;` (NaN stays NaN; unlike `f32::min`).
trait MinJava {
    fn min_java(self, cap: f32) -> f32;
}

impl MinJava for f32 {
    fn min_java(self, cap: f32) -> f32 {
        if self > cap { cap } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gen_config::GenConfig;
    use mc_worldgen_config::{biome, BaseKind};

    /// `get_biome` through the area cache gives what a fresh window gives (`get_biomes(x, z, 1, 1)`), over many seeds, on and off
    /// the cached chunks (more areas than slots, so entries are replaced and asked for again), for negative coordinates too.
    #[test]
    fn cached_get_biome_equals_a_fresh_window() {
        let mut hills = GenConfig::vanilla(BaseKind::VanillaDefault);
        hills.layers.biome_table = vec![(biome::EXTREME_HILLS, 1.0), (biome::PLAINS, 1.0)];
        let cfgs = [GenConfig::vanilla(BaseKind::VanillaDefault), GenConfig::vanilla(BaseKind::VanillaLargeBiomes), hills];
        let r = JavaRandom::new(4242);
        let mut checked = 0;
        for (n, cfg) in cfgs.iter().enumerate() {
            for seed in [1i64, 12345, -777] {
                let mut s = BiomeSource::with_gen_config(seed + n as i64, cfg);
                let mut fresh = BiomeSource::with_gen_config(seed + n as i64, cfg);
                let mut points = Vec::new();
                for _ in 0..300 {
                    points.push((r.next_int_bounded(6000) - 3000, r.next_int_bounded(6000) - 3000));
                }
                // (the same points twice, and neighbours inside one chunk, so hits and replacements both happen)
                for round in 0..3 {
                    for &(x, z) in &points {
                        let (x, z) = (x + round, z - round);
                        let want = fresh.get_biomes(x, z, 1, 1)[0];
                        assert_eq!(s.get_biome(x, z).id, s.custom.get(want).id, "seed {seed} at {x},{z}");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 5000);
    }

    #[test]
    fn fixed_source_and_empty_cache() {
        let mut s = BiomeSource::fixed(biome::PLAINS, 0.8, 0.4);
        assert_eq!(s.get_biome(-5, 99).id, biome::PLAINS);
        assert!(s.area_cache.is_empty());
    }
}
