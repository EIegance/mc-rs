//! `net.minecraft.world.biome.Biome`: the fields world generation reads, for the 23 biomes of 1.6.4.
//!
//! Values are exactly those set by `Biome.<clinit>` (constructor defaults, subclass constructors, then the chained
//! setters), checked against the original by the `biomesrc` suite.

use crate::biome_layer::biome as id;

/// Block ids used by world generation (`Block.X.id`).
pub mod block {
    pub const AIR: u8 = 0;
    pub const STONE: u8 = 1;
    pub const GRASS: u8 = 2;
    pub const DIRT: u8 = 3;
    pub const BEDROCK: u8 = 7;
    pub const FLOWING_WATER: u8 = 8;
    pub const WATER: u8 = 9;
    pub const FLOWING_LAVA: u8 = 10;
    pub const LAVA: u8 = 11;
    pub const SAND: u8 = 12;
    pub const SANDSTONE: u8 = 24;
    pub const SNOW_LAYER: u8 = 78;
    pub const ICE: u8 = 79;
    pub const MYCELIUM: u8 = 110;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biome {
    pub id: i32,
    pub name: &'static str,
    pub base_height: f32,
    pub height_variation: f32,
    pub temperature: f32,
    pub downfall: f32,
    pub surface_block: u8,
    pub subsurface_block: u8,
    snowy: bool,
    rainy: bool,
}

impl Biome {
    pub fn is_snowy(&self) -> bool {
        self.snowy
    }

    /// `isRainy`: snowy biomes never rain.
    pub fn is_rainy(&self) -> bool {
        if self.snowy { false } else { self.rainy }
    }

    pub fn is_humid(&self) -> bool {
        self.downfall > 0.85f32
    }

    pub fn scaled_temperature(&self) -> i32 {
        (self.temperature * 65536.0f32) as i32
    }

    pub fn scaled_downfall(&self) -> i32 {
        (self.downfall * 65536.0f32) as i32
    }

    /// `Biome.BY_ID[id]` (ids 23..255 are null in the original).
    pub fn by_id(id: i32) -> Option<&'static Biome> {
        BIOMES.get(usize::try_from(id).ok()?)
    }

    /// `Biome.BY_ID[id]` for ids produced by the layers (always registered).
    pub fn get(id: i32) -> &'static Biome {
        &BIOMES[id as usize]
    }

    /// The biome of a band biome definition (WG-E1): one `&'static Biome` per distinct definition, made on first use and kept for the life of the
    /// process (a handful of small records; the lookups of a world return the same reference). Its terrain numbers are the plains' (a band biome
    /// shapes nothing, it is only ever read for climate, surface blocks and weather).
    pub fn custom(def: &mc_worldgen_config::BandBiome) -> &'static Biome {
        Self::custom_shaped(
            def.id,
            &def.title,
            def.temperature,
            def.rainfall,
            def.top_block,
            def.filler_block,
            def.snowy,
            def.rainy,
            def.base_height_or_default(),
            def.height_variation_or_default(),
        )
    }

    /// [`Self::custom`] from the plain numbers (the client builds its band biomes from the `MCRS|Biomes` definitions, which carry no blocks).
    #[allow(clippy::too_many_arguments)]
    pub fn custom_raw(id: i32, title: &str, temperature: f32, rainfall: f32, top_block: i32, filler_block: i32, snowy: bool, rainy: bool) -> &'static Biome {
        Self::custom_shaped(id, title, temperature, rainfall, top_block, filler_block, snowy, rainy, 0.1, 0.3)
    }

    /// [`Self::custom`] with the terrain numbers of a surface biome (WG-F1): the plains' 0.1 / 0.3 for a band biome.
    #[allow(clippy::too_many_arguments)]
    pub fn custom_shaped(
        id: i32,
        title: &str,
        temperature: f32,
        rainfall: f32,
        top_block: i32,
        filler_block: i32,
        snowy: bool,
        rainy: bool,
        base_height: f32,
        height_variation: f32,
    ) -> &'static Biome {
        use std::sync::{Mutex, OnceLock};
        type Key = (i32, String, u32, u32, i32, i32, bool, bool, u32, u32);
        static MADE: OnceLock<Mutex<Vec<(Key, &'static Biome)>>> = OnceLock::new();
        let key: Key = (id, title.to_string(), temperature.to_bits(), rainfall.to_bits(), top_block, filler_block, snowy, rainy, base_height.to_bits(), height_variation.to_bits());
        let mut made = MADE.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, b)) = made.iter().find(|(k, _)| *k == key) {
            return b;
        }
        let name: &'static str = Box::leak(title.to_string().into_boxed_str());
        let biome: &'static Biome = Box::leak(Box::new(Biome {
            id,
            name,
            base_height,
            height_variation,
            temperature,
            downfall: rainfall,
            surface_block: top_block as u8,
            subsurface_block: filler_block as u8,
            snowy,
            rainy,
        }));
        made.push((key, biome));
        biome
    }
}

/// The custom biomes (surface biomes, WG-F1) of one generator config, resolved once: `get(id)` is `Biome::get` for the 23 vanilla ids and the config's
/// definition for a custom id. A config without custom biomes holds an empty list, so every lookup is the static table's.
#[derive(Clone, Debug, Default)]
pub struct CustomBiomes {
    list: Vec<&'static Biome>,
}

impl CustomBiomes {
    pub fn new(defs: &[mc_worldgen_config::BandBiome]) -> Self {
        Self { list: defs.iter().map(Biome::custom).collect() }
    }

    pub fn from_config(cfg: &mc_worldgen_config::GenConfig) -> Self {
        Self::new(&cfg.band_biomes)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The custom biome with this id, if the config defines it.
    pub fn custom(&self, id: i32) -> Option<&'static Biome> {
        self.list.iter().copied().find(|b| b.id == id)
    }

    /// `Biome.BY_ID[id]` for an id of this config's layer stack (`Biome::get` for the vanilla ids; plains for an id nothing defines).
    #[inline]
    pub fn get(&self, id: i32) -> &'static Biome {
        match BIOMES.get(id as usize) {
            Some(b) if id >= 0 => b,
            _ => self.custom(id).unwrap_or(&BIOMES[1]),
        }
    }
}

use block::*;

/// Constructor defaults: grass/dirt, height 0.1/0.3, temperature 0.5, downfall 0.5, rainy, not snowy.
#[allow(clippy::too_many_arguments)]
const fn b(
    id: i32,
    name: &'static str,
    base_height: f32,
    height_variation: f32,
    temperature: f32,
    downfall: f32,
    surface_block: u8,
    subsurface_block: u8,
    snowy: bool,
    rainy: bool,
) -> Biome {
    Biome { id, name, base_height, height_variation, temperature, downfall, surface_block, subsurface_block, snowy, rainy }
}

#[rustfmt::skip]
pub static BIOMES: [Biome; 23] = [
    b(id::OCEAN,                 "Ocean",               -1.0, 0.4, 0.5,  0.5, GRASS,    DIRT,  false, true),
    b(id::PLAINS,                "Plains",               0.1, 0.3, 0.8,  0.4, GRASS,    DIRT,  false, true),
    b(id::DESERT,                "Desert",               0.1, 0.2, 2.0,  0.0, SAND,     SAND,  false, false),
    b(id::EXTREME_HILLS,         "Extreme Hills",        0.3, 1.5, 0.2,  0.3, GRASS,    DIRT,  false, true),
    b(id::FOREST,                "Forest",               0.1, 0.3, 0.7,  0.8, GRASS,    DIRT,  false, true),
    b(id::TAIGA,                 "Taiga",                0.1, 0.4, 0.05, 0.8, GRASS,    DIRT,  true,  true),
    b(id::SWAMPLAND,             "Swampland",           -0.2, 0.1, 0.8,  0.9, GRASS,    DIRT,  false, true),
    b(id::RIVER,                 "River",               -0.5, 0.0, 0.5,  0.5, GRASS,    DIRT,  false, true),
    b(id::HELL,                  "Hell",                 0.1, 0.3, 2.0,  0.0, GRASS,    DIRT,  false, false),
    b(id::THE_END,               "Sky",                  0.1, 0.3, 0.5,  0.5, DIRT,     DIRT,  false, false),
    b(id::FROZEN_OCEAN,          "FrozenOcean",         -1.0, 0.5, 0.0,  0.5, GRASS,    DIRT,  true,  true),
    b(id::FROZEN_RIVER,          "FrozenRiver",         -0.5, 0.0, 0.0,  0.5, GRASS,    DIRT,  true,  true),
    b(id::ICE_PLAINS,            "Ice Plains",           0.1, 0.3, 0.0,  0.5, GRASS,    DIRT,  true,  true),
    b(id::ICE_MOUNTAINS,         "Ice Mountains",        0.3, 1.3, 0.0,  0.5, GRASS,    DIRT,  true,  true),
    b(id::MUSHROOM_ISLAND,       "MushroomIsland",       0.2, 1.0, 0.9,  1.0, MYCELIUM, DIRT,  false, true),
    b(id::MUSHROOM_ISLAND_SHORE, "MushroomIslandShore", -1.0, 0.1, 0.9,  1.0, MYCELIUM, DIRT,  false, true),
    b(id::BEACH,                 "Beach",                0.0, 0.1, 0.8,  0.4, SAND,     SAND,  false, true),
    b(id::DESERT_HILLS,          "DesertHills",          0.3, 0.8, 2.0,  0.0, SAND,     SAND,  false, false),
    b(id::FOREST_HILLS,          "ForestHills",          0.3, 0.7, 0.7,  0.8, GRASS,    DIRT,  false, true),
    b(id::TAIGA_HILLS,           "TaigaHills",           0.3, 0.8, 0.05, 0.8, GRASS,    DIRT,  true,  true),
    b(id::EXTREME_HILLS_EDGE,    "Extreme Hills Edge",   0.2, 0.8, 0.2,  0.3, GRASS,    DIRT,  false, true),
    b(id::JUNGLE,                "Jungle",               0.2, 0.4, 1.2,  0.9, GRASS,    DIRT,  false, true),
    b(id::JUNGLE_HILLS,          "JungleHills",          1.8, 0.5, 1.2,  0.9, GRASS,    DIRT,  false, true),
];
