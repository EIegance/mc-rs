//! The vanilla data tables `GenConfig::vanilla` is built from.

use crate::types::{BiomeDecorator, BiomeKind};

/// `(biome, kind, [lily pad, tree, flower, grass, dead bush, mushroom, sugarcane, cactus, gravel patch, sand patch,
/// clay patch, huge mushroom] attempts, place lakes)` per `Biome.BY_ID` entry. Copied from mc-core's generated
/// `decorator_table.rs` (checked against the oracle golden); mc-core's `gen_config` tests compare the two tables.
#[rustfmt::skip]
const ROWS: [(i32, BiomeKind, [i32; 12], bool); 23] = [
    (0, BiomeKind::Ocean, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (1, BiomeKind::StoneBeach, [0, -999, 4, 10, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (2, BiomeKind::Desert, [0, -999, 2, 1, 2, 0, 50, 10, 1, 3, 1, 0], true),
    (3, BiomeKind::ExtremeHills, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (4, BiomeKind::Forest, [0, 10, 2, 2, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (5, BiomeKind::Taiga, [0, 10, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (6, BiomeKind::Swamp, [4, 2, -999, 1, 1, 8, 10, 0, 1, 3, 1, 0], true),
    (7, BiomeKind::River, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (8, BiomeKind::Hell, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (9, BiomeKind::TheEnd, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (10, BiomeKind::Ocean, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (11, BiomeKind::River, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (12, BiomeKind::Ice, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (13, BiomeKind::Ice, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (14, BiomeKind::Mushroom, [0, -100, -100, -100, 0, 1, 0, 0, 1, 3, 1, 1], true),
    (15, BiomeKind::Mushroom, [0, -100, -100, -100, 0, 1, 0, 0, 1, 3, 1, 1], true),
    (16, BiomeKind::Beach, [0, -999, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (17, BiomeKind::Desert, [0, -999, 2, 1, 2, 0, 50, 10, 1, 3, 1, 0], true),
    (18, BiomeKind::Forest, [0, 10, 2, 2, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (19, BiomeKind::Taiga, [0, 10, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (20, BiomeKind::ExtremeHills, [0, 0, 2, 1, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (21, BiomeKind::Jungle, [0, 50, 4, 25, 0, 0, 0, 0, 1, 3, 1, 0], true),
    (22, BiomeKind::Jungle, [0, 50, 4, 25, 0, 0, 0, 0, 1, 3, 1, 0], true),
];

/// The vanilla per-biome decorator counts, one entry per biome id 0..=22.
pub fn decorators() -> Vec<BiomeDecorator> {
    ROWS.iter()
        .map(|&(biome, kind, a, place_lakes)| BiomeDecorator {
            biome,
            kind,
            lily_pad_attempts: a[0] as f64,
            tree_attempts: a[1] as f64,
            flower_attempts: a[2] as f64,
            grass_attempts: a[3] as f64,
            dead_bush_attempts: a[4] as f64,
            mushroom_attempts: a[5] as f64,
            sugarcane_attempts: a[6] as f64,
            cactus_attempts: a[7] as f64,
            gravel_patch_attempts: a[8] as f64,
            sand_patch_attempts: a[9] as f64,
            clay_patch_attempts: a[10] as f64,
            huge_mushroom_attempts: a[11] as f64,
            place_lakes,
            water_lake_chance: None,
            lava_lake_chance: None,
            cave_amount: None,
            ravine_amount: None,
            surface_ruins: None,
        })
        .collect()
}
