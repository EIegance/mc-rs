//! Small builders the region presets share (WG-PRESETS-A): a surface biome with the usual spawns, curve layers, rules.

use crate::decoration::{DecorationExt, FeatureKind, FeatureRule, TreeKind, TreeWeight};
use crate::layers::{LayerKind, LayerMask, TerrainLayer};
use crate::shaping::{BiomeShaping, CurvePoint};
use crate::types::{BandBiome, BandSpawns, BiomeColors, BiomeKind, SpawnEntry};

/// Hands out the custom biome ids of a preset, from the first free one (40; the Beta set takes 40..=50 where it is used).
pub struct Ids(pub i32);

impl Ids {
    pub fn take(&mut self) -> i32 {
        let id = self.0;
        self.0 += 1;
        id
    }
}

pub fn pts(v: &[(f32, f32)]) -> Vec<CurvePoint> {
    v.iter().map(|&(at, offset)| CurvePoint { at, offset }).collect()
}

/// The overworld's mobs (the numbers of the Beta set's biomes).
pub fn spawns(creatures: bool) -> BandSpawns {
    BandSpawns {
        monsters: ["Spider", "Zombie", "Skeleton", "Creeper", "Slime"].iter().map(|n| SpawnEntry::new(n, 10, 4, 4)).chain([SpawnEntry::new("Enderman", 1, 1, 4)]).collect(),
        creatures: if creatures {
            vec![SpawnEntry::new("Sheep", 12, 4, 4), SpawnEntry::new("Pig", 10, 4, 4), SpawnEntry::new("Chicken", 10, 4, 4), SpawnEntry::new("Cow", 8, 4, 4)]
        } else {
            Vec::new()
        },
        ambient: vec![SpawnEntry::new("Bat", 10, 8, 8)],
        water: vec![SpawnEntry::new("Squid", 10, 4, 4)],
    }
}

/// A surface biome: no decoration, no terrain terms; the caller fills in what it needs.
#[allow(clippy::too_many_arguments)]
pub fn biome(id: i32, name: &str, title: &str, kind: BiomeKind, temperature: f32, rainfall: f32, top: i32, filler: i32, grass: u32, foliage: u32) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = name.into();
    b.id = id;
    b.title = title.into();
    b.kind = kind;
    b.temperature = temperature;
    b.rainfall = rainfall;
    b.snowy = false;
    b.rainy = true;
    b.top_block = top;
    b.filler_block = filler;
    b.colors = BiomeColors::new(grass, foliage, 0x3F76E4, 0x78A7FF);
    b.decorator = BandBiome::no_decoration(id, kind);
    b.spawns = spawns(true);
    b
}

/// The decoration of a biome (made on first use).
pub fn deco(b: &mut BandBiome) -> &mut DecorationExt {
    b.decoration.get_or_insert_with(DecorationExt::default)
}

pub fn rule(feature: FeatureKind, count: f64) -> FeatureRule {
    FeatureRule::new(feature, count)
}

pub fn trees(list: &[(TreeKind, u32)]) -> Vec<TreeWeight> {
    list.iter().map(|&(tree, weight)| TreeWeight { tree, weight }).collect()
}

/// The height blend radius of the biome's edges (blocks).
pub fn blend(b: &mut BandBiome, radius: i32) {
    b.shaping = Some(BiomeShaping { blend_radius: Some(radius), ..BiomeShaping::default() });
}

pub fn layer(kind: LayerKind, name: &str) -> TerrainLayer {
    TerrainLayer::new(kind).named(name)
}

pub fn height_mask(min: f32, max: f32, fade: f32) -> LayerMask {
    LayerMask::Height { min, max, fade }
}

pub fn region_mask(field: &str, min: f32, max: f32, fade: f32) -> LayerMask {
    LayerMask::Region { field: field.into(), min, max, fade }
}
