//! The decoration toolkit of a custom biome (world gen project, WG-F4): a weighted tree mix, a list of feature rules with their own count,
//! height range and placement, the colours' extra fog, and the structures a biome may start.
//!
//! Everything here is optional and lives on a [`BandBiome`](crate::BandBiome) (`decoration`, `structures`); a biome without them decorates
//! exactly as WG-F3 did, and a config without them hashes as before (the keys leave the document while they are absent / default).
//!
//! The features are the 1.6.4 generators (`feature.rs` / `tree.rs` of mc-core) with their vanilla parameters; a rule only chooses how
//! often and where they are tried.

use serde::{Deserialize, Serialize};

use crate::types::YRange;

/// The most trees in a mix.
pub const MAX_TREE_MIX: usize = 9;
/// The most feature rules of one biome.
pub const MAX_FEATURE_RULES: usize = 24;
/// The most attempts per chunk one rule may ask for.
pub const MAX_RULE_COUNT: f64 = 256.0;

/// A tree the generator can place (`Biome.pickTree` returns one of these).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeKind {
    Oak,
    BigOak,
    Birch,
    /// The bushy taiga spruce.
    Spruce,
    /// The tall taiga pine.
    Pine,
    Swamp,
    /// The jungle's tree (4 to 10 tall, vines).
    Jungle,
    JungleBush,
    /// The giant jungle tree (10 to 29 tall).
    GiantJungle,
}

impl TreeKind {
    pub const ALL: [TreeKind; 9] =
        [TreeKind::Oak, TreeKind::BigOak, TreeKind::Birch, TreeKind::Spruce, TreeKind::Pine, TreeKind::Swamp, TreeKind::Jungle, TreeKind::JungleBush, TreeKind::GiantJungle];

    /// The name in the document.
    pub fn id(self) -> &'static str {
        match self {
            TreeKind::Oak => "oak",
            TreeKind::BigOak => "big_oak",
            TreeKind::Birch => "birch",
            TreeKind::Spruce => "spruce",
            TreeKind::Pine => "pine",
            TreeKind::Swamp => "swamp",
            TreeKind::Jungle => "jungle",
            TreeKind::JungleBush => "jungle_bush",
            TreeKind::GiantJungle => "giant_jungle",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TreeKind::Oak => "Oak",
            TreeKind::BigOak => "Big oak",
            TreeKind::Birch => "Birch",
            TreeKind::Spruce => "Spruce (bushy)",
            TreeKind::Pine => "Pine (tall)",
            TreeKind::Swamp => "Swamp tree",
            TreeKind::Jungle => "Jungle tree",
            TreeKind::JungleBush => "Jungle bush",
            TreeKind::GiantJungle => "Giant jungle tree",
        }
    }
}

/// One entry of a tree mix: the chance of a tree is `weight` over the sum of all weights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeWeight {
    pub tree: TreeKind,
    pub weight: u32,
}

/// What a rule's attempt is judged on: the column the attempt was drawn at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// Wherever the attempt lands.
    #[default]
    Anywhere,
    /// Only where the top of the column is dry (not water or lava).
    Surface,
    /// Only where the top of the column is water.
    Underwater,
}

impl Placement {
    pub fn is_default(&self) -> bool {
        *self == Placement::Anywhere
    }
}

/// The vanilla feature a rule tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    /// A tree of the biome's mix (or its class's `pickTree`), at the ground.
    Tree,
    Grass,
    Fern,
    /// Dandelion.
    Flower,
    Rose,
    BrownMushroom,
    RedMushroom,
    HugeMushroom,
    /// Sugar cane.
    Reeds,
    Cactus,
    Pumpkin,
    LilyPad,
    DeadBush,
    SandPatch,
    ClayPatch,
    GravelPatch,
    /// A vein of `block` (`VeinFeature`), `size` blocks.
    Ore,
    WaterLake,
    LavaLake,
    WaterSpring,
    LavaSpring,
}

impl FeatureKind {
    pub const ALL: [FeatureKind; 21] = [
        FeatureKind::Tree,
        FeatureKind::Grass,
        FeatureKind::Fern,
        FeatureKind::Flower,
        FeatureKind::Rose,
        FeatureKind::BrownMushroom,
        FeatureKind::RedMushroom,
        FeatureKind::HugeMushroom,
        FeatureKind::Reeds,
        FeatureKind::Cactus,
        FeatureKind::Pumpkin,
        FeatureKind::LilyPad,
        FeatureKind::DeadBush,
        FeatureKind::SandPatch,
        FeatureKind::ClayPatch,
        FeatureKind::GravelPatch,
        FeatureKind::Ore,
        FeatureKind::WaterLake,
        FeatureKind::LavaLake,
        FeatureKind::WaterSpring,
        FeatureKind::LavaSpring,
    ];

    pub fn id(self) -> &'static str {
        match self {
            FeatureKind::Tree => "tree",
            FeatureKind::Grass => "grass",
            FeatureKind::Fern => "fern",
            FeatureKind::Flower => "flower",
            FeatureKind::Rose => "rose",
            FeatureKind::BrownMushroom => "brown_mushroom",
            FeatureKind::RedMushroom => "red_mushroom",
            FeatureKind::HugeMushroom => "huge_mushroom",
            FeatureKind::Reeds => "reeds",
            FeatureKind::Cactus => "cactus",
            FeatureKind::Pumpkin => "pumpkin",
            FeatureKind::LilyPad => "lily_pad",
            FeatureKind::DeadBush => "dead_bush",
            FeatureKind::SandPatch => "sand_patch",
            FeatureKind::ClayPatch => "clay_patch",
            FeatureKind::GravelPatch => "gravel_patch",
            FeatureKind::Ore => "ore",
            FeatureKind::WaterLake => "water_lake",
            FeatureKind::LavaLake => "lava_lake",
            FeatureKind::WaterSpring => "water_spring",
            FeatureKind::LavaSpring => "lava_spring",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FeatureKind::Tree => "Trees",
            FeatureKind::Grass => "Tall grass",
            FeatureKind::Fern => "Ferns",
            FeatureKind::Flower => "Dandelions",
            FeatureKind::Rose => "Roses",
            FeatureKind::BrownMushroom => "Brown mushrooms",
            FeatureKind::RedMushroom => "Red mushrooms",
            FeatureKind::HugeMushroom => "Huge mushrooms",
            FeatureKind::Reeds => "Sugar cane",
            FeatureKind::Cactus => "Cacti",
            FeatureKind::Pumpkin => "Pumpkins",
            FeatureKind::LilyPad => "Lily pads",
            FeatureKind::DeadBush => "Dead bushes",
            FeatureKind::SandPatch => "Sand patches",
            FeatureKind::ClayPatch => "Clay patches",
            FeatureKind::GravelPatch => "Gravel patches",
            FeatureKind::Ore => "Ore veins",
            FeatureKind::WaterLake => "Water lakes",
            FeatureKind::LavaLake => "Lava lakes",
            FeatureKind::WaterSpring => "Water springs",
            FeatureKind::LavaSpring => "Lava springs",
        }
    }

    /// Whether the rule's `y` is the height an attempt is drawn at (`nextInt(max - min) + min`); otherwise the feature is placed at the
    /// ground and `y` only limits the ground heights it may grow on.
    pub fn draws_y(self) -> bool {
        !matches!(self, FeatureKind::Tree | FeatureKind::HugeMushroom | FeatureKind::SandPatch | FeatureKind::ClayPatch | FeatureKind::GravelPatch)
    }

    /// Whether `block` / `size` mean something to the feature.
    pub fn takes_size(self) -> bool {
        matches!(self, FeatureKind::Ore | FeatureKind::SandPatch | FeatureKind::ClayPatch | FeatureKind::GravelPatch)
    }

    pub fn takes_block(self) -> bool {
        self == FeatureKind::Ore
    }
}

/// One decoration rule: `count` attempts per chunk of one vanilla feature, drawn after the biome's own decoration.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FeatureRule {
    pub feature: FeatureKind,
    /// Attempts per chunk; a decimal is a chance (0.25 = one chunk in four) as everywhere in the config.
    #[serde(with = "crate::decimal::num")]
    pub count: f64,
    /// Heights (world y, `[min, max)`): the draw range of a feature that draws a height, the ground heights a ground feature may grow
    /// on. Absent = the vanilla range of the feature (`decoration.*_y`), no limit for a ground feature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<YRange>,
    #[serde(default, skip_serializing_if = "Placement::is_default")]
    pub place: Placement,
    /// Ore: the block of the vein. Absent = coal ore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<i32>,
    /// Ore: the vein size; patches: their size. Absent = the vanilla size (ore 8, sand 7, clay 4, gravel 6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i32>,
}

impl FeatureRule {
    pub fn new(feature: FeatureKind, count: f64) -> Self {
        Self { feature, count, y: None, place: Placement::Anywhere, block: None, size: None }
    }
}

/// The decoration of a custom biome beyond the counts of its `decorator` (WG-F4).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DecorationExt {
    /// The trees the biome grows, with weights: a tree attempt (the decorator's `tree_attempts`, extra tree, and the `tree` rules) picks one by
    /// weight (one `nextInt(total)` draw). Empty = the biome class's `pickTree`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trees: Vec<TreeWeight>,
    /// Rules, run in order after the biome's own decoration and ores.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<FeatureRule>,
}

impl DecorationExt {
    pub fn is_empty(&self) -> bool {
        self.trees.is_empty() && self.features.is_empty()
    }
}

/// Which structures may start in a custom biome (WG-F4). Vanilla biomes keep their own rules; a custom biome starts none of them unless
/// switched on.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BiomeStructures {
    /// Villages may start here (and may be built over it).
    #[serde(default)]
    pub villages: bool,
    #[serde(default)]
    pub desert_temple: bool,
    #[serde(default)]
    pub jungle_temple: bool,
    #[serde(default)]
    pub witch_hut: bool,
    /// Strongholds may be moved into it by the position search.
    #[serde(default)]
    pub strongholds: bool,
}

impl BiomeStructures {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn any_temple(&self) -> bool {
        self.desert_temple || self.jungle_temple || self.witch_hut
    }
}
