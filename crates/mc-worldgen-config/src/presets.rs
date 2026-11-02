//! Built-in presets: `vanilla` (the exact default config) and a few small examples. Each one is a plain
//! [`WorldgenConfig`] that validates and round-trips like any file.

use crate::document::WorldgenConfig;
use crate::types::{biome, BandBiome, BandRule, BaseKind, GenConfig};

/// A preset's id and what it does (for the Create World list and the app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub const PRESETS: [PresetInfo; 7] = [
    PresetInfo { id: "vanilla", title: "Vanilla", description: "Exactly the 1.6.4 world generation." },
    PresetInfo { id: "vanilla-large-biomes", title: "Large Biomes", description: "Vanilla with the large biomes layer stack (biome zoom 6)." },
    PresetInfo { id: "more-mountains", title: "More Mountains", description: "Extreme hills are four times as likely as any other land biome." },
    PresetInfo { id: "rare-diamonds", title: "Rare Diamonds", description: "Diamond veins of 4 blocks instead of 7, only in the lowest 12 layers." },
    PresetInfo { id: "wild-caves", title: "Wild Caves", description: "Caves start in every third chunk instead of every fifteenth." },
    PresetInfo {
        id: "tall-mountains",
        title: "Tall Mountains",
        description: "Extreme hills are common and their peaks reach 300-480 blocks, snowy Frozen Peaks above y 200 and Deep Caverns under y 0, caves up into the peaks. Needs a tall world.",
    },
    PresetInfo {
        id: "beta-1.7.3",
        title: "Beta 1.7.3",
        description: "The whole world is made by the Beta 1.7.3 generator: its terrain, caves, ores, dungeons, trees and 11 climate biomes, 128 blocks tall.",
    },
];

/// Presets that are no longer offered but stay resolvable by id, because their frozen output is pinned (`worldgen_frozen.txt`): the
/// definition a preset had before it changed.
pub const LEGACY_PRESET_IDS: [&str; 1] = ["tall-mountains-classic"];

/// The ids of all presets, `vanilla` first.
pub fn preset_ids() -> impl Iterator<Item = &'static str> {
    PRESETS.iter().map(|p| p.id)
}

/// The preset with this id.
pub fn preset(id: &str) -> Option<WorldgenConfig> {
    let make = |base: BaseKind, edit: &dyn Fn(&mut GenConfig)| {
        let mut gen = GenConfig::vanilla(base);
        edit(&mut gen);
        WorldgenConfig::new(id, base, gen)
    };
    let default = BaseKind::VanillaDefault;
    Some(match id {
        "vanilla" => WorldgenConfig::vanilla(),
        "vanilla-large-biomes" => make(BaseKind::VanillaLargeBiomes, &|_| {}),
        "more-mountains" => make(default, &|g| {
            for (b, w) in g.layers.biome_table.iter_mut() {
                if *b == biome::EXTREME_HILLS {
                    *w = 4.0;
                }
            }
        }),
        "rare-diamonds" => make(default, &|g| {
            for o in g.ores.iter_mut().filter(|o| o.block == 56) {
                o.size = 4;
                o.max_y = 12;
            }
        }),
        "wild-caves" => make(default, &|g| g.carvers.caves.rarity = 3.0),
        // the first Tall Mountains (WG-D7): a plain snow line instead of the vertical biomes; kept for its pinned output
        "tall-mountains-classic" => make(default, &|g| {
            tall_mountains(g);
            g.surface.snow_line = 330;
        }),
        // WG-E1: the snow comes from a band biome (Frozen Peaks above y 200 on mountains) and the world below y 0 is the Deep Caverns biome
        "tall-mountains" => make(default, &|g| {
            tall_mountains(g);
            g.band_biomes = vec![BandBiome::deep_caverns(), BandBiome::frozen_peaks()];
            g.bands = vec![BandRule::deep_caverns(), BandRule::frozen_peaks()];
            // WG-G1: the deep diamonds only pay next to air (exposed 1.5x the y 11 density, hidden 0.25x)
            g.deep.ores = crate::types::DeepConfig::balanced_ores();
        }),
        // WG-BETA-1: the b1.7.3 generator for the whole world (`mc_core::beta`), with its 11 biomes
        "beta-1.7.3" => make(default, &|g| {
            g.beta = Some(crate::types::BetaTerrain::default());
            g.band_biomes = BandBiome::beta_set();
        }),
        _ => return None,
    })
}

/// The terrain of the Tall Mountains presets: extreme hills four times as likely, peaks to 300-480, caves reaching up into them.
fn tall_mountains(g: &mut GenConfig) {
    for (b, w) in g.layers.biome_table.iter_mut() {
        if *b == biome::EXTREME_HILLS {
            *w = 4.0;
        }
    }
    g.terrain.max_height = 512;
    g.terrain.height_scale = 7.0;
    g.carvers.max_y = 440;
    g.carvers.caves.y_span = 360;
    g.carvers.ravines.y_span = 240;
}
