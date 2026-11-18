//! Built-in presets: `vanilla` (the exact default config) and a few small examples. Each one is a plain
//! [`WorldgenConfig`] that validates and round-trips like any file.

use crate::caves::apply_cave_preset;
use crate::document::WorldgenConfig;
use crate::types::{biome, BandBiome, BandRule, BaseKind, GenConfig};

mod chalk;
mod extra;
mod fjord;
mod frontier;
mod hollows;
mod kit;
mod lands;
mod peaks;
mod range;
mod volcano;
mod wilds;

use kit::Ids;

/// A preset's id and what it does (for the Create World list and the app).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetInfo {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub const PRESETS: [PresetInfo; 48] = [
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
    PresetInfo {
        id: "chalk-coasts",
        title: "Chalk Coasts",
        description: "Along some temperate coasts the beach is a white chalk cliff (the Cliffs of Dover) with sea stacks, needles and an arch in the water.",
    },
    PresetInfo {
        id: "grand-range",
        title: "Grand Range",
        description: "A rare long mountain range like the Grand Tetons: steep over a calm grassy valley, snow high up and ice on the tallest summits. Peaks to about y 230.",
    },
    PresetInfo {
        id: "grand-range-tall",
        title: "Grand Range (tall)",
        description: "The Grand Range at full scale: summits to about y 440 with snow from y 250 and ice from y 330. Needs a tall world.",
    },
    PresetInfo {
        id: "volcanoes",
        title: "Volcanoes",
        description: "A rare volcano in fertile, lush land: a stone cone with a hollow inside, ledges of life and lava deep down, open at the crater.",
    },
    PresetInfo {
        id: "volcanoes-tall",
        title: "Volcanoes (tall)",
        description: "Volcanoes at full scale: cones 200 to 320 blocks high, a wide hollow with ledges and a lava pool deep down. Needs a tall world.",
    },
    PresetInfo {
        id: "frontier",
        title: "Frontier",
        description: "A rare region of mesa highlands in banded clay with buttes and hoodoos, dry valleys with villages, small pine hills and canyon rivers.",
    },
    PresetInfo {
        id: "beta-lands",
        title: "Beta Lands",
        description: "A rare region of Beta 1.7.3 terrain (its seas, overhangs, trees and 11 climate biomes) inside the normal world.",
    },
    PresetInfo {
        id: "wonders",
        title: "Wonders",
        description: "All the rare places in one world: chalk coasts, the Grand Range, volcanoes, the frontier and Beta Lands.",
    },
    PresetInfo {
        id: "wonders-tall",
        title: "Wonders (tall)",
        description: "Wonders at full scale: a 440-block Grand Range and 320-block volcanoes. Needs a tall world.",
    },
    // WG-PRESETS-B (PRESETS-2 section 5): our own biomes, a cold fjord region, three cave worlds and the bigger Wonders
    PresetInfo {
        id: "more-biomes",
        title: "More Biomes",
        description: "Eight new biomes in the vanilla spirit: Wildflower Meadow, Birch Highlands, Bayou, Karst Spires, Old-Growth Taiga, Tidal Shoals, Glacier Coast and Salt Flats.",
    },
    PresetInfo {
        id: "fjordland",
        title: "Fjordland",
        description: "A rare region of snowy taiga mountains on a cold coast, cut by long inlets that the sea fills.",
    },
    PresetInfo {
        id: "lush-grottos",
        title: "Lush Grottos",
        description: "Rare mossy caverns with grass floors, pools with clay bottoms and mushrooms; the vanilla caves stay.",
    },
    PresetInfo {
        id: "lava-tubes",
        title: "Lava Tubes",
        description: "Long round tunnels with gravel floors and lava pooling in the low parts of some regions; the vanilla caves stay.",
    },
    PresetInfo {
        id: "echoing-chasms",
        title: "Echoing Chasms",
        description: "Few but deep and narrow rifts that open to the sky, with water hidden in their walls and side passages; no ravines.",
    },
    PresetInfo {
        id: "wonders-plus",
        title: "Wonders+",
        description: "Wonders with the eight new biomes, Fjordland and Lava Tubes added.",
    },
    PresetInfo {
        id: "wonders-plus-tall",
        title: "Wonders+ (tall)",
        description: "Wonders+ at full scale: a 440-block Grand Range and 320-block volcanoes. Needs a tall world.",
    },
    // WG-PRESETS-C (PRESETS-3): taller mountains with valleys, three new lands, four cave worlds
    PresetInfo {
        id: "jagged-peaks",
        title: "Jagged Peaks",
        description: "A rare cold massif: warped jagged crags with snow and glacier ice, glacial troughs and river valleys leading in through snowy spruce slopes and an alpine meadow. Peaks to about y 240.",
    },
    PresetInfo {
        id: "jagged-peaks-tall",
        title: "Jagged Peaks (tall)",
        description: "The Jagged Peaks at full scale: a wider massif with summits to about y 470, snow from y 245 and ice from y 335. Needs a tall world.",
    },
    PresetInfo {
        id: "stony-peaks",
        title: "Stony Peaks",
        description: "A rare temperate massif: bare rock summits banded with gravel and light stone, rock steps on the slopes, a moor of hummocks, shrubs and boulders, a highland meadow with lakes. Peaks to about y 225.",
    },
    PresetInfo {
        id: "stony-peaks-tall",
        title: "Stony Peaks (tall)",
        description: "The Stony Peaks at full scale: summits to about y 430 with a dusting of snow on the very top. Needs a tall world.",
    },
    PresetInfo {
        id: "peaks-and-valleys",
        title: "Peaks+Valleys",
        description: "Both massifs (Jagged Peaks and Stony Peaks) and the three New Lands in one world.",
    },
    PresetInfo {
        id: "peaks-and-valleys-tall",
        title: "Peaks+Valleys (tall)",
        description: "Peaks and Valleys at full scale: 470-block jagged peaks and 430-block stony peaks. Needs a tall world.",
    },
    PresetInfo {
        id: "new-lands",
        title: "New Lands",
        description: "Three new biomes: Sandstone Canyons (a banded tableland cut by slot canyons), Atolls (ring islands round a lagoon) and Highland Lochs (a cold moor full of lakes).",
    },
    PresetInfo { id: "winding-caverns", title: "Winding Caverns", description: "Long winding spaghetti tunnels that join small rooms; plain stone, nothing special. Vanilla caves a little rarer." },
    PresetInfo { id: "cheese-hollows", title: "Cheese Hollows", description: "Big hollow chambers with pillars near the surface and thin noodle passages between them, gravel on some floors." },
    PresetInfo {
        id: "underground-rivers",
        title: "Underground Rivers",
        description: "Round tunnels at one level whose low parts fill with water: rivers and lakes to boat through under the ground, with sand and clay beds. The vanilla caves stay.",
    },
    PresetInfo {
        id: "cathedral-halls",
        title: "Cathedral Halls",
        description: "Tall narrow halls like slot canyons under the ground, in some regions only, with a few light wells open to the sky. The vanilla caves stay.",
    },
    // WG-PRESETS-D: eight more biomes of our own, one preset each (`presets/wilds.rs`)
    PresetInfo {
        id: "alpine-tarns",
        title: "Alpine Tarns",
        description: "A rare grand mountain bowl with one or two big turquoise lakes on its floor, ringed by cliffs, crags, scree, boulders and sparse thin conifers.",
    },
    PresetInfo {
        id: "maple-ridges",
        title: "Maple Ridges",
        description: "One new biome in the forests: long winding ridges under a red and amber autumn canopy, dark-trunked maples, pumpkins and fallen logs.",
    },
    PresetInfo {
        id: "terraced-hills",
        title: "Terraced Hills",
        description: "One new biome in the jungles: bright green hills cut into steps, shrub thickets and melons on the treads, a lone jungle tree here and there.",
    },
    PresetInfo {
        id: "red-arches",
        title: "Red Arches",
        description: "One new biome in the deserts: red banded slickrock with thin winding rock fins, stone arches, balanced rocks and a canyon river.",
    },
    PresetInfo {
        id: "basalt-shore",
        title: "Basalt Shore",
        description: "Along some cool coasts the beach is a field of black basalt columns stepping down into a dark sea, with more columns standing in the water.",
    },
    PresetInfo {
        id: "fungal-hollow",
        title: "Fungal Hollow",
        description: "One new biome in forests and swamps: damp hollows of mycelium under big oaks, mushrooms everywhere and giant ones taller than the trees.",
    },
    PresetInfo {
        id: "dune-sea",
        title: "Dune Sea",
        description: "One new biome in the deserts: tall winding dunes with sandstone outcrops, and palm oases round a pool where a hollow reaches the water.",
    },
    PresetInfo {
        id: "ice-needles",
        title: "Ice Needles",
        description: "One new biome in the ice plains: a snowfield of ice spikes, a few towers with a crowd of small ones round them.",
    },
    // WG-PRESETS-E: six biomes whose ground is opened up, one preset each (`presets/hollows.rs`)
    PresetInfo {
        id: "cenote-jungle",
        title: "Cenote Jungle",
        description: "One new biome in the jungles: a flat jungle shelf pocked with round cenotes, turquoise water deep in each, and flooded tunnels under it at the same water level.",
    },
    PresetInfo {
        id: "hollow-hills",
        title: "Hollow Hills",
        description: "One new biome in the forests: round green hills that are hollow, their sides open into pillared chambers with grass on the floor.",
    },
    PresetInfo {
        id: "geyser-basin",
        title: "Geyser Basin",
        description: "One new biome in the taiga: a pale mineral flat with rimmed hot pools, a few lava vents and bleached snags, over lava tubes whose steam vents reach the air.",
    },
    PresetInfo {
        id: "windcut-steppe",
        title: "Windcut Steppe",
        description: "One new biome in the deserts: a dry grass plain with rows of banded sandstone whalebacks all cut by one wind, over low wind caves.",
    },
    PresetInfo {
        id: "crevasse-glacier",
        title: "Crevasse Glacier",
        description: "One new biome in the ice plains: a snowfield over blue ice cut by narrow crevasses, wind-packed snow ridges, meltwater tunnels in the ice.",
    },
    PresetInfo {
        id: "sunken-groves",
        title: "Sunken Groves",
        description: "One new biome in the forests: an open upland meadow with wide collapsed hollows, a dense grove or a pond down in each, over the caverns still standing.",
    },
];

/// The presets of the places (WG-PRESETS-A): they use layers, regions, formations, extra carvers and band biomes, which the older presets and their
/// "the document is what it was" tests do not. Those tests walk [`older_preset_ids`].
pub const PLACE_PRESET_IDS: [&str; 41] = [
    "chalk-coasts",
    "grand-range",
    "grand-range-tall",
    "volcanoes",
    "volcanoes-tall",
    "frontier",
    "beta-lands",
    "wonders",
    "wonders-tall",
    // WG-PRESETS-B
    "more-biomes",
    "fjordland",
    "lush-grottos",
    "lava-tubes",
    "echoing-chasms",
    "wonders-plus",
    "wonders-plus-tall",
    // WG-PRESETS-C
    "jagged-peaks",
    "jagged-peaks-tall",
    "stony-peaks",
    "stony-peaks-tall",
    "peaks-and-valleys",
    "peaks-and-valleys-tall",
    "new-lands",
    "winding-caverns",
    "cheese-hollows",
    "underground-rivers",
    "cathedral-halls",
    // WG-PRESETS-D
    "alpine-tarns",
    "maple-ridges",
    "terraced-hills",
    "red-arches",
    "basalt-shore",
    "fungal-hollow",
    "dune-sea",
    "ice-needles",
    // WG-PRESETS-E
    "cenote-jungle",
    "hollow-hills",
    "geyser-basin",
    "windcut-steppe",
    "crevasse-glacier",
    "sunken-groves",
];

/// The ids of the presets that existed before the places, `vanilla` first.
pub fn older_preset_ids() -> impl Iterator<Item = &'static str> {
    preset_ids().filter(|i| !PLACE_PRESET_IDS.contains(i))
}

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
        // WG-PRESETS-A (PRESETS-2 section 4): the requested places, each alone and all together
        "chalk-coasts" => make(default, &|g| {
            chalk::add(g, &mut Ids(40));
        }),
        "grand-range" => make(default, &|g| range::add(g, &mut Ids(40), false, 0)),
        "grand-range-tall" => make(default, &|g| range::add(g, &mut Ids(40), true, 0)),
        "volcanoes" => make(default, &|g| volcano::add(g, &mut Ids(40), false, 0)),
        "volcanoes-tall" => make(default, &|g| volcano::add(g, &mut Ids(40), true, 0)),
        "frontier" => make(default, &|g| frontier::add(g, &mut Ids(40), 0)),
        "beta-lands" => make(default, &|g| {
            g.band_biomes = BandBiome::beta_set();
            g.layers.regions.push(crate::regions::RegionDef::beta_lands());
        }),
        "wonders" => make(default, &|g| {
            wonders(g, false);
        }),
        "wonders-tall" => make(default, &|g| {
            wonders(g, true);
        }),
        // WG-PRESETS-B: our own biomes, the fjords, the cave worlds, and Wonders with the lot (Wonders itself is frozen, so the bigger one is a new preset)
        "more-biomes" => make(default, &|g| {
            extra::add_all(g, &mut Ids(40));
        }),
        "fjordland" => make(default, &|g| {
            fjord::add(g, &mut Ids(40), 0);
        }),
        "lush-grottos" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "lush-grottos", false).expect("preset")),
        "lava-tubes" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "lava-tubes", false).expect("preset")),
        "echoing-chasms" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "echoing-chasms", false).expect("preset")),
        "wonders-plus" => make(default, &|g| wonders_plus(g, false)),
        "wonders-plus-tall" => make(default, &|g| wonders_plus(g, true)),
        // WG-PRESETS-C (PRESETS-3): the two massifs, the new lands, the cave worlds
        "jagged-peaks" => make(default, &|g| {
            peaks::add_jagged(g, &mut Ids(40), false, 0);
        }),
        "jagged-peaks-tall" => make(default, &|g| {
            peaks::add_jagged(g, &mut Ids(40), true, 0);
        }),
        "stony-peaks" => make(default, &|g| {
            peaks::add_stony(g, &mut Ids(40), false, 0);
        }),
        "stony-peaks-tall" => make(default, &|g| {
            peaks::add_stony(g, &mut Ids(40), true, 0);
        }),
        "peaks-and-valleys" => make(default, &|g| peaks_and_valleys(g, false)),
        "peaks-and-valleys-tall" => make(default, &|g| peaks_and_valleys(g, true)),
        "new-lands" => make(default, &|g| {
            lands::add_all(g, &mut Ids(40));
        }),
        "winding-caverns" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "winding-caverns", false).expect("preset")),
        "cheese-hollows" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "cheese-hollows", false).expect("preset")),
        "underground-rivers" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "underground-rivers", false).expect("preset")),
        "cathedral-halls" => make(default, &|g| g.carvers = apply_cave_preset(&g.carvers, "cathedral-halls", false).expect("preset")),
        // WG-PRESETS-D: the wild biomes, one per preset
        id if wilds::IDS.contains(&id) => make(default, &|g| {
            wilds::add(g, &mut Ids(40), id);
        }),
        // WG-PRESETS-E: the hollow lands, one biome per preset
        id if hollows::IDS.contains(&id) => make(default, &|g| {
            hollows::add(g, &mut Ids(40), id);
        }),
        _ => return None,
    })
}

/// Every rare place in one world. The Beta set keeps ids 40..=50; the rest follow. The regions are placed in this order and keep 512 blocks clear of
/// the earlier ones, so no two overlap.
fn wonders(g: &mut GenConfig, tall: bool) -> i32 {
    g.band_biomes = BandBiome::beta_set();
    let mut ids = Ids(51);
    chalk::add(g, &mut ids);
    range::add(g, &mut ids, tall, 0);
    volcano::add(g, &mut ids, tall, 256);
    frontier::add(g, &mut ids, 256);
    g.layers.regions.push(crate::regions::RegionDef::beta_lands());
    if let Some(r) = g.layers.regions.last_mut() {
        r.allow.not_within = 256;
    }
    ids.0
}

/// Wonders plus the eight new biomes, Fjordland (the last region: where it overlaps an earlier one, the earlier wins) and the Lava Tubes (added to the extra carvers,
/// which already hold the volcano hollows). That makes 32 band biomes, the most a config may have.
fn wonders_plus(g: &mut GenConfig, tall: bool) {
    let next = wonders(g, tall);
    let mut ids = Ids(next);
    extra::add_all(g, &mut ids);
    fjord::add(g, &mut ids, 0);
    if let Some(tubes) = apply_cave_preset(&g.carvers, "lava-tubes", false) {
        g.carvers.extra.extend(tubes.extra);
    }
}

/// Both massifs (the Stony Peaks keep 512 blocks clear of the Jagged Peaks) and the three New Lands in one world.
fn peaks_and_valleys(g: &mut GenConfig, tall: bool) {
    let mut ids = Ids(40);
    peaks::add_jagged(g, &mut ids, tall, 0);
    peaks::add_stony(g, &mut ids, tall, 512);
    lands::add_all(g, &mut ids);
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
