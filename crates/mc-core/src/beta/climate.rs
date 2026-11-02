//! `BiomeSource` of b1.7.3: simplex temperature / downfall / mix noises, and the 64 x 64 biome lookup table (BETA173.md section 4).

use super::noise::PerlinSimplexNoise;
use mc_jvm::JavaRandom;
use std::sync::OnceLock;

/// The 11 overworld biomes, in the golden's index order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BetaBiome {
    Rainforest = 0,
    Swampland = 1,
    SeasonalForest = 2,
    Forest = 3,
    Savanna = 4,
    Shrubland = 5,
    Taiga = 6,
    Desert = 7,
    Plains = 8,
    IceDesert = 9,
    Tundra = 10,
}

impl BetaBiome {
    pub const ALL: [BetaBiome; 11] = [
        BetaBiome::Rainforest,
        BetaBiome::Swampland,
        BetaBiome::SeasonalForest,
        BetaBiome::Forest,
        BetaBiome::Savanna,
        BetaBiome::Shrubland,
        BetaBiome::Taiga,
        BetaBiome::Desert,
        BetaBiome::Plains,
        BetaBiome::IceDesert,
        BetaBiome::Tundra,
    ];

    pub fn from_index(i: u8) -> BetaBiome {
        Self::ALL[(i as usize).min(10)]
    }

    /// `surfaceBlock` / `subsurfaceBlock`: grass over dirt, sand over sand for the desert and the ice desert.
    pub fn surface(self) -> (u8, u8) {
        match self {
            BetaBiome::Desert | BetaBiome::IceDesert => (12, 12),
            _ => (2, 3),
        }
    }
}

fn table() -> &'static [BetaBiome; 4096] {
    static T: OnceLock<Box<[BetaBiome; 4096]>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new([BetaBiome::Plains; 4096]);
        for ti in 0..64 {
            for di in 0..64 {
                t[ti + di * 64] = compute(ti as f32 / 63.0f32, di as f32 / 63.0f32);
            }
        }
        t
    })
}

/// `Biome.computeBiome(temperature, downfall)` (floats).
pub fn compute(temperature: f32, downfall: f32) -> BetaBiome {
    let d = downfall * temperature;
    let t = temperature;
    if t < 0.1f32 {
        return BetaBiome::Tundra;
    }
    if d < 0.2f32 {
        if t < 0.5f32 {
            BetaBiome::Tundra
        } else if t < 0.95f32 {
            BetaBiome::Savanna
        } else {
            BetaBiome::Desert
        }
    } else if d > 0.5f32 && t < 0.7f32 {
        BetaBiome::Swampland
    } else if t < 0.5f32 {
        BetaBiome::Taiga
    } else if t < 0.97f32 {
        if d < 0.35f32 {
            BetaBiome::Shrubland
        } else {
            BetaBiome::Forest
        }
    } else if d < 0.45f32 {
        BetaBiome::Plains
    } else if d < 0.9f32 {
        BetaBiome::SeasonalForest
    } else {
        BetaBiome::Rainforest
    }
}

/// `Biome.getBiome(temperature, downfall)`
pub fn lookup(temperature: f64, downfall: f64) -> BetaBiome {
    let t = (temperature * 63.0) as i32;
    let d = (downfall * 63.0) as i32;
    table()[(t + d * 64) as usize]
}

pub struct BiomeSource {
    temperature: PerlinSimplexNoise,
    downfall: PerlinSimplexNoise,
    mix: PerlinSimplexNoise,
}

/// The climate of a rectangle of columns, `x * size_z + z` (the generator's `temperatures` / `downfalls`).
pub struct Climate {
    pub biomes: Vec<BetaBiome>,
    pub temperatures: Vec<f64>,
    pub downfalls: Vec<f64>,
}

impl BiomeSource {
    pub fn new(seed: i64) -> Self {
        BiomeSource {
            temperature: PerlinSimplexNoise::new(&JavaRandom::new(seed.wrapping_mul(9871)), 4),
            downfall: PerlinSimplexNoise::new(&JavaRandom::new(seed.wrapping_mul(39811)), 4),
            mix: PerlinSimplexNoise::new(&JavaRandom::new(seed.wrapping_mul(543321)), 2),
        }
    }

    /// `getBiomes(x, z, size, size)` with the temperatures and downfalls it leaves behind (the noise regions use `size_x` twice, as the source).
    pub fn get_biomes(&self, x: i32, z: i32, size_x: i32, size_z: i32) -> Climate {
        let mut temps = self.temperature.get_region(x as f64, z as f64, size_x, size_x, 0.025f32 as f64, 0.025f32 as f64, 0.25);
        let mut downs = self.downfall.get_region(x as f64, z as f64, size_x, size_x, 0.05f32 as f64, 0.05f32 as f64, 0.3333333333333333);
        let noises = self.mix.get_region(x as f64, z as f64, size_x, size_x, 0.25, 0.25, 0.5882352941176471);
        let mut biomes = Vec::with_capacity((size_x * size_z) as usize);
        let mut i = 0usize;
        for _xi in 0..size_x {
            for _zi in 0..size_z {
                let m = noises[i] * 1.1 + 0.5;
                let a = 0.01;
                let b = 1.0 - a;
                let mut t = (temps[i] * 0.15 + 0.7) * b + m * a;
                let a = 0.002;
                let b = 1.0 - a;
                let mut d = (downs[i] * 0.15 + 0.5) * b + m * a;
                t = 1.0 - (1.0 - t) * (1.0 - t);
                t = t.clamp(0.0, 1.0);
                d = d.clamp(0.0, 1.0);
                temps[i] = t;
                downs[i] = d;
                biomes.push(lookup(t, d));
                i += 1;
            }
        }
        Climate { biomes, temperatures: temps, downfalls: downs }
    }

    /// `getBiome(x, z)`
    pub fn get_biome(&self, x: i32, z: i32) -> BetaBiome {
        self.get_biomes(x, z, 1, 1).biomes[0]
    }

    /// `getTemperatures(x, z, size_x, size_z)` (the snow pass).
    pub fn get_temperatures(&self, x: i32, z: i32, size_x: i32, size_z: i32) -> Vec<f64> {
        let mut temps = self.temperature.get_region(x as f64, z as f64, size_x, size_z, 0.025f32 as f64, 0.025f32 as f64, 0.25);
        let noises = self.mix.get_region(x as f64, z as f64, size_x, size_z, 0.25, 0.25, 0.5882352941176471);
        let mut i = 0usize;
        for _xi in 0..size_x {
            for _zi in 0..size_z {
                let m = noises[i] * 1.1 + 0.5;
                let a = 0.01;
                let b = 1.0 - a;
                let mut t = (temps[i] * 0.15 + 0.7) * b + m * a;
                t = 1.0 - (1.0 - t) * (1.0 - t);
                temps[i] = t.clamp(0.0, 1.0);
                i += 1;
            }
        }
        temps
    }
}
