//! Built-in presets: `vanilla` (the exact default config) and a few small examples. Each one is a plain
//! [`WorldgenConfig`] that validates and round-trips like any file.

use crate::document::WorldgenConfig;
use crate::types::{biome, BaseKind, GenConfig};

/// A preset's id and what it does (for the Create World list and the app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub const PRESETS: [PresetInfo; 6] = [
    PresetInfo { id: "vanilla", title: "Vanilla", description: "Exactly the 1.6.4 world generation." },
    PresetInfo { id: "vanilla-large-biomes", title: "Large Biomes", description: "Vanilla with the large biomes layer stack (biome zoom 6)." },
    PresetInfo { id: "more-mountains", title: "More Mountains", description: "Extreme hills are four times as likely as any other land biome." },
    PresetInfo { id: "rare-diamonds", title: "Rare Diamonds", description: "Diamond veins of 4 blocks instead of 7, only in the lowest 12 layers." },
    PresetInfo { id: "wild-caves", title: "Wild Caves", description: "Caves start in every third chunk instead of every fifteenth." },
    PresetInfo {
        id: "tall-mountains",
        title: "Tall Mountains",
        description: "Extreme hills are common and their peaks reach 300-480 blocks, with snow above y 330 and caves up into the peaks. Needs a tall world.",
    },
];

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
        "tall-mountains" => make(default, &|g| {
            for (b, w) in g.layers.biome_table.iter_mut() {
                if *b == biome::EXTREME_HILLS {
                    *w = 4.0;
                }
            }
            g.terrain.max_height = 512;
            g.terrain.height_scale = 7.0;
            g.surface.snow_line = 330;
            // caves and ravines reach up into the peaks
            g.carvers.max_y = 440;
            g.carvers.caves.y_span = 360;
            g.carvers.ravines.y_span = 240;
        }),
        _ => return None,
    })
}
