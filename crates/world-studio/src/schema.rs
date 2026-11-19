//! The schema the parameter pages are generated from: one [`Spec`] per kind of value in `GenConfig` (label, control, range
//! as the validator of `mc-worldgen-config` states it, tooltip), the pages and their sections, and the walk that finds every
//! value of a document and the spec of its control.
//!
//! The values themselves come from the document's JSON (`model::gen_value`), so a field added to `GenConfig` shows up in
//! `instances` at once; the tests then fail until it has a spec and a page (`every_field_has_a_control`), and the range of
//! every control is checked against the real validator (`ranges_match_the_validator`).

use serde_json::Value;

/// How a value is edited, and the range the validator accepts.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// Whole number, inclusive bounds; `i32::MIN` / `i32::MAX` = no bound.
    Int { lo: i32, hi: i32 },
    /// A decimal count, chance or weight (WG-DEC), inclusive bounds; `step` is the drag speed (and the size of a keyboard step).
    Dec { lo: f64, hi: f64, step: f64 },
    /// Number, inclusive upper bound; the lower bound is exclusive when `open_lo`; infinities = no bound.
    Float { lo: f64, hi: f64, open_lo: bool },
    Bool,
    /// A fixed set of names: (JSON string, label).
    Choice(&'static [(&'static str, &'static str)]),
    /// A biome id, picked by name (vanilla `0..=22`).
    Biome,
    /// A block id the generator can place (`1..=159`, `170..=173`), shown with its name.
    Block,
    /// Shown, not edited.
    ReadOnly,
}

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    /// The path with its first index turned into `[]` (`ores[].size`, `layers.biome_table[][1]`).
    pub pat: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub tip: &'static str,
    /// The validator checks this value together with another (a range's min and max, a distance and its gap): its message
    /// can sit on the parent path, and a value inside the range can still be refused.
    pub cross: bool,
    /// ST-ONBOARD: jargon or fine tuning; the page keeps the row behind its "Advanced" fold and the tooltip names the setting.
    pub adv: bool,
}

impl Spec {
    /// Marks the row as Advanced.
    pub const fn adv(self) -> Spec {
        Spec { adv: true, ..self }
    }
}

const NONE: i32 = i32::MIN;
const MAX: i32 = i32::MAX;

const fn int(pat: &'static str, label: &'static str, lo: i32, hi: i32, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Int { lo, hi }, tip, cross: false, adv: false }
}
const fn int_x(pat: &'static str, label: &'static str, lo: i32, hi: i32, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Int { lo, hi }, tip, cross: true, adv: false }
}
/// A number between `lo` and `hi` (both included).
const fn flt(pat: &'static str, label: &'static str, lo: f64, hi: f64, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Float { lo, hi, open_lo: false }, tip, cross: false, adv: false }
}
/// A number above 0.
const fn pos(pat: &'static str, label: &'static str, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Float { lo: 0.0, hi: f64::INFINITY, open_lo: true }, tip, cross: false, adv: false }
}
/// Any finite number.
const fn fin(pat: &'static str, label: &'static str, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Float { lo: f64::NEG_INFINITY, hi: f64::INFINITY, open_lo: false }, tip, cross: false, adv: false }
}
/// A decimal number (a count, a chance or a weight) between `lo` and `hi`; `step` is the drag speed.
const fn dec(pat: &'static str, label: &'static str, lo: f64, hi: f64, step: f64, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Dec { lo, hi, step }, tip, cross: false, adv: false }
}
const fn boolean(pat: &'static str, label: &'static str, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Bool, tip, cross: false, adv: false }
}
const fn biome(pat: &'static str, label: &'static str, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Biome, tip, cross: false, adv: false }
}
const fn block(pat: &'static str, label: &'static str, tip: &'static str) -> Spec {
    Spec { pat, label, kind: Kind::Block, tip, cross: false, adv: false }
}

const ORE_DIST: &[(&str, &str)] = &[("linear", "Linear"), ("triangular", "Triangular")];
/// What carved cells below the fill level become (`Fill`, WG-F6).
pub const FILLS: &[(&str, &str)] = &[("lava", "Lava"), ("water", "Water"), ("air", "Nothing (air)")];
const BIOME_KINDS: &[(&str, &str)] = &[
    ("beach", "Beach"),
    ("desert", "Desert"),
    ("extreme_hills", "Extreme hills"),
    ("forest", "Forest"),
    ("hell", "Hell"),
    ("ice", "Ice"),
    ("jungle", "Jungle"),
    ("mushroom", "Mushroom"),
    ("ocean", "Ocean"),
    ("river", "River"),
    ("stone_beach", "Plains / stone beach"),
    ("swamp", "Swamp"),
    ("taiga", "Taiga"),
    ("the_end", "The End"),
];

const Y: i32 = 256;
/// The top of the tallest world (the carvers and the terrain may reach it, WG-D7).
const YT: i32 = 512;
const CHANCE: i32 = 1_000_000;
const ATTEMPTS: i32 = 10_000;

/// The names of the seven noise sets, in `terrain.octaves` order.
pub const OCTAVE_NAMES: [&str; 7] = ["Min limit", "Max limit", "Main", "Surface", "Scale", "Depth", "Forest"];

/// Every kind of value, in the order the pages show them.
pub static SPECS: &[Spec] = &[
    // -- layers
    biome("layers.biome_table[][0]", "Biome", "A biome the land layer can pick."),
    Spec {
        pat: "layers.biome_table[][1]",
        label: "Weight",
        kind: Kind::Dec { lo: 0.0, hi: 100_000.0, step: 0.05 },
        tip: "How often this biome is picked compared with the others: a pick draws a number below the sum of all weights. 1 for every entry is vanilla; 0 never picks it; decimals are allowed (0.5 = half as likely as a biome with 1). A nonzero weight is at least 0.0001. The sum must stay at or below 100000 and above 0.",
        cross: true,
        adv: false,
    },
    int("layers.biome_zooms", "Zooms after the biome pick", 0, 8, "How often the picked biome map is enlarged before the hills step. Vanilla 2.").adv(),
    int("layers.zoom_count", "Biome size (zooms)", 0, 10, "How often the biome map is enlarged: every step doubles the width of a biome region. Vanilla 4, large biomes 6. Each biome can also be made larger or smaller than this: Size in the Biome rarity table above (vanilla biomes) or on the Surface biomes page (your own)."),
    int("layers.river_zoom_extra", "River zooms (extra)", 0, 8, "The river layer is enlarged this many times more than the biomes: higher = wider apart and smoother rivers. Vanilla 2.").adv(),
    dec("layers.island_chance", "Land island chance (1 in)", 1.0, CHANCE as f64, 0.1, "The first layer makes land where a roll of 1 in this many hits: lower = more land. Vanilla 10. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("layers.snowy_chance", "Snowy region chance (1 in)", 1.0, CHANCE as f64, 0.1, "A cold region starts where a roll of 1 in this many hits: lower = more snow. Vanilla 5. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("layers.mushroom_chance", "Mushroom island chance (1 in)", 1.0, CHANCE as f64, 0.1, "A mushroom island starts in open ocean where a roll of 1 in this many hits. Vanilla 100. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("layers.hills_chance", "Hills chance (1 in)", 1.0, CHANCE as f64, 0.1, "A biome turns into its hills variant where a roll of 1 in this many hits. Vanilla 3. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    biome("layers.cold_keep", "Cold regions keep", "The one biome picked inside a snowy region that stays as it is. Vanilla Taiga. Your own biomes: Surface biomes page (Weighted pick, Snowy regions)."),
    biome("layers.cold_fallback", "Cold regions turn into", "Every other pick inside a snowy region becomes this biome. Vanilla Ice Plains. Your own biomes: Surface biomes page (Weighted pick, Snowy regions)."),
    // -- ores
    block("ores[].block", "Block", "The ore block id. Veins replace stone."),
    int("ores[].size", "Vein size", 1, 128, "Up to this many blocks per vein."),
    dec("ores[].count", "Veins per chunk", 0.0, ATTEMPTS as f64, 0.05, "How many veins are tried in every chunk. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int_x("ores[].min_y", "Lowest y", 0, Y, "Linear: the lowest layer. Triangular: the centre of the triangle."),
    int_x("ores[].max_y", "Highest y", 0, Y, "Linear: the first layer above the range (so 128 = layers 0 to 127). Triangular: the spread around the centre (1 or more)."),
    Spec {
        pat: "ores[].dist",
        label: "Height distribution",
        kind: Kind::Choice(ORE_DIST),
        tip: "Linear: every layer in the range is equally likely. Triangular: most veins at the centre, fewer towards the edges (lapis lazuli).",
        cross: false,
        adv: false,
    },
    // -- carvers
    int("carvers.range", "Reach (chunks)", 2, 16, "How many chunks around a chunk a cave or ravine start can lie (2 or more: a tunnel is reach * 16 - 16 blocks long). Vanilla 8."),
    int("carvers.lava_level", "Lava below y", 0, Y - 1, "Carved cells below this layer fill with lava. Vanilla 10."),
    int("carvers.max_y", "Highest carved y", 1, YT - 1, "Carving stops at this layer (or the top of the terrain, whichever is lower). Vanilla 120; tall mountains need more."),
    Spec {
        pat: "carvers.liquid",
        label: "Fills with",
        kind: Kind::Choice(FILLS),
        tip: "What the carved cells below the lava level become: lava (vanilla), water (flooded caves) or nothing. Extra carvers have their own fill.",
        cross: false,
        adv: false,
    },
    boolean("carvers.caves.enabled", "Caves", "Turn the ordinary caves off to make a world without them. Ravines are separate."),
    int("carvers.caves.count_max", "Caves per start (max)", 1, 1000, "Caves per start: a random number below a random number below a random number below this. Vanilla 40."),
    dec("carvers.caves.rarity", "Rarity (1 start in)", 1.0, 100_000.0, 0.1, "Only one start in this many has caves: lower = more caves. Vanilla 15. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("carvers.caves.y_span", "Start height span", 1, YT, "A cave starts at a random height below a random number below this plus the offset. Vanilla 120.").adv(),
    int("carvers.caves.y_off", "Start height offset", 1, YT, "Added to the random start height of a cave (see the start height span). Vanilla 8.").adv(),
    dec("carvers.caves.room_chance", "Round room (1 cave in)", 1.0, 100_000.0, 0.1, "One cave in this many starts with a round room. Vanilla 4. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("carvers.caves.extra_tunnels", "Tunnels out of a room (max)", 1, 100, "A room adds up to this many tunnels. Vanilla 4."),
    flt("carvers.caves.size", "Width factor", 0.25, 3.0, "How wide the tunnels and rooms are compared with vanilla: 2 = twice as wide. Vanilla 1."),
    boolean("carvers.ravines.enabled", "Ravines", "Turn ravines (the deep canyons in the ground) off to make a world without them."),
    dec("carvers.ravines.rarity", "Rarity (1 start in)", 1.0, 100_000.0, 0.1, "One start in this many has a ravine: lower = more ravines. Vanilla 50. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("carvers.ravines.y_span", "Start height span", 1, YT, "A ravine starts at a random height below a random number below this plus the offset, plus the minimum. Vanilla 40.").adv(),
    int("carvers.ravines.y_off", "Start height offset", 1, YT, "Added to the random start height of a ravine (see the start height span). Vanilla 8.").adv(),
    int("carvers.ravines.y_min", "Lowest start y", 0, YT - 1, "The lowest y a ravine can start at: this is added to the random start height. Vanilla 20.").adv(),
    pos("carvers.ravines.height_ratio", "Height over width", "How tall the ravine's cross-section is compared with its width. Vanilla 3."),
    flt("carvers.ravines.size", "Width factor", 0.25, 3.0, "How wide the ravines are compared with vanilla: 2 = twice as wide. Vanilla 1."),
    // -- features
    dec("features.water_lake_chance", "Water lake (1 chunk in)", 0.0, CHANCE as f64, 0.1, "A water lake is tried in one chunk in this many (not in deserts). Vanilla 4. 0 = none: no water lakes in the world. A biome can have its own number (Decoration page). Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("features.water_lake_y", "Water lake height", 1, Y, "A water lake lies below a random layer under this. Vanilla 128."),
    dec("features.lava_lake_chance", "Lava lake (1 chunk in)", 0.0, CHANCE as f64, 0.1, "A lava lake is tried in one chunk in this many. Vanilla 8. 0 = none: no lava lakes in the world. A biome can have its own number (Decoration page). Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("features.lava_lake_span", "Lava lake height span", 1, Y, "A lava lake lies at a random height below a random number below this plus the offset. Vanilla 120.").adv(),
    int("features.lava_lake_off", "Lava lake height offset", 1, Y, "See the lava lake height span. Vanilla 8.").adv(),
    int("features.lava_lake_surface", "Lava lake surface level", 0, Y - 1, "A lava lake above this layer only gets through with the chance below. Vanilla 63."),
    dec("features.lava_lake_surface_chance", "Surface lava lake (1 in)", 1.0, CHANCE as f64, 0.1, "The chance of a lava lake above the surface level. Vanilla 10. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("features.dungeon_attempts", "Dungeon attempts per chunk", 0.0, 1000.0, 0.05, "How many dungeons are tried in every chunk (each one needs a fitting room in the rock). Vanilla 8. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int("features.dungeon_y", "Dungeon height", 1, Y, "A dungeon is tried below a random layer under this. Vanilla 128."),
    dec("features.water_spring.count", "Water springs per chunk", 0.0, ATTEMPTS as f64, 0.05, "Attempts per chunk. Vanilla 50. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int("features.water_spring.span", "Water spring height span", 1, Y, "Height: a random number below a random number below this plus the offset. Vanilla 120.").adv(),
    int("features.water_spring.off", "Water spring height offset", 1, Y, "See the water spring height span. Vanilla 8.").adv(),
    dec("features.lava_spring.count", "Lava springs per chunk", 0.0, ATTEMPTS as f64, 0.05, "Attempts per chunk. Vanilla 20. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int("features.lava_spring.span", "Lava spring height span", 1, Y, "Height: three nested random numbers, the first below this. Vanilla 112.").adv(),
    int("features.lava_spring.off", "Lava spring height offset", 1, Y, "See the lava spring height span. Vanilla 8.").adv(),
    int("features.lava_spring.off2", "Lava spring height offset 2", 1, Y, "See the lava spring height span. Vanilla 8.").adv(),
    // -- decoration: shared rules
    int_x("decoration.sand_size", "Sand patch size", 3, 128, "Blocks per sand patch. Vanilla 7. While a biome places sand patches (attempts above 0) the size is 9 at most: a bigger patch can reach a chunk that is not loaded yet, and the generator then stops with 'Already decorating' (a quirk of the original)."),
    int_x("decoration.clay_size", "Clay patch size", 3, 128, "Blocks per clay patch. Vanilla 4. While a biome places clay patches (attempts above 0) the size is 9 at most: a bigger patch can reach a chunk that is not loaded yet, and the generator then stops with 'Already decorating' (a quirk of the original)."),
    block("decoration.gravel_block", "Gravel patch block", "The block of the gravel loop. Vanilla 12 (sand: the original's bug, kept)."),
    int_x("decoration.gravel_size", "Gravel patch size", 3, 128, "Blocks per gravel patch. Vanilla 7. While a biome places gravel patches (attempts above 0) the size is 9 at most (7 for a block that looks at its neighbours when placed: torch, rail, fluid, chest): a bigger patch can reach a chunk that is not loaded yet, and the generator then stops with 'Already decorating' (a quirk of the original)."),
    dec("decoration.extra_tree_chance", "Extra tree (1 chunk in)", 1.0, CHANCE as f64, 0.1, "One more tree in one chunk in this many. Vanilla 10. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("decoration.second_flower_chance", "Second flower kind (1 in)", 1.0, CHANCE as f64, 0.1, "After each flower, a second kind with a chance of 1 in this. Vanilla 4. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("decoration.extra_sugarcane_attempts", "Sugar cane attempts (every biome)", 0.0, ATTEMPTS as f64, 0.05, "The attempts of the sugar cane loop every biome has. Vanilla 10. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decoration.pumpkin_chance", "Pumpkin patch (1 chunk in)", 1.0, CHANCE as f64, 0.1, "Vanilla 32. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("decoration.brown_mushroom_chance", "Brown mushroom (1 in)", 1.0, CHANCE as f64, 0.1, "Per attempt and once per chunk. Vanilla 4. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("decoration.red_mushroom_chance", "Red mushroom (1 in)", 1.0, CHANCE as f64, 0.1, "Per attempt and once per chunk. Vanilla 8. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    // -- decoration: height ranges
    int_x("decoration.flower_y.min", "Flowers: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.flower_y.max", "Flowers: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.grass_y.min", "Grass: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.grass_y.max", "Grass: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.dead_bush_y.min", "Dead bushes: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.dead_bush_y.max", "Dead bushes: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.lily_pad_y.min", "Lily pads: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.lily_pad_y.max", "Lily pads: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.mushroom_y.min", "Mushrooms: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.mushroom_y.max", "Mushrooms: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.sugarcane_y.min", "Sugar cane: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.sugarcane_y.max", "Sugar cane: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.cactus_y.min", "Cactus: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.cactus_y.max", "Cactus: highest y", 0, Y, "The first layer above the range.").adv(),
    int_x("decoration.pumpkin_y.min", "Pumpkins: lowest y", 0, Y, "Heights are drawn from min up to (not including) max.").adv(),
    int_x("decoration.pumpkin_y.max", "Pumpkins: highest y", 0, Y, "The first layer above the range.").adv(),
    // -- decoration: per biome
    Spec { pat: "decorators[].biome", label: "Biome", kind: Kind::ReadOnly, tip: "The biome this row belongs to.", cross: false, adv: false },
    Spec {
        pat: "decorators[].kind",
        label: "Biome class",
        kind: Kind::Choice(BIOME_KINDS),
        tip: "The class of the biome decides which trees and plants it grows and what else it decorates.",
        cross: false,
        adv: false,
    },
    dec("decorators[].lily_pad_attempts", "Lily pads", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].tree_attempts", "Trees", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none (vanilla -999 in biomes without trees). Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].flower_attempts", "Flowers", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].grass_attempts", "Grass", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].dead_bush_attempts", "Dead bushes", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].mushroom_attempts", "Mushrooms", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].sugarcane_attempts", "Sugar cane", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].cactus_attempts", "Cactus", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].gravel_patch_attempts", "Gravel patches", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].sand_patch_attempts", "Sand patches", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].clay_patch_attempts", "Clay patches", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    dec("decorators[].huge_mushroom_attempts", "Huge mushrooms", f64::NEG_INFINITY, ATTEMPTS as f64, 0.05, "Attempts per chunk; a negative number means none. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    boolean("decorators[].place_lakes", "Lakes allowed", "Whether lakes are placed in this biome."),
    // -- biome extras
    dec("biome_extras.desert_well_chance", "Desert well (1 chunk in)", 1.0, CHANCE as f64, 0.1, "Vanilla 1000. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("biome_extras.emerald_base", "Emeralds in hills: base", 0.0, ATTEMPTS as f64, 0.05, "Extreme hills: emerald attempts per chunk = base + a random number below the extra. Vanilla 3. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int("biome_extras.emerald_extra", "Emeralds in hills: extra", 1, ATTEMPTS, "The random part of the emerald attempts in extreme hills: base + a number below this. Vanilla 6."),
    int("biome_extras.emerald_y_span", "Emerald height span", 1, Y, "Emeralds lie at a random layer below this plus the minimum. Vanilla 28.").adv(),
    int("biome_extras.emerald_y_min", "Emerald lowest y", 0, Y - 1, "The lowest layer emeralds can lie at (the height span is added to it). Vanilla 4.").adv(),
    dec("biome_extras.silverfish_count", "Silverfish veins in hills", 0.0, ATTEMPTS as f64, 0.05, "Extreme hills: veins of monster eggs per chunk. Vanilla 7. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int("biome_extras.silverfish_size", "Silverfish vein size", 1, 128, "How many blocks one silverfish (monster egg) vein holds at most. Vanilla 8."),
    int("biome_extras.silverfish_max_y", "Silverfish highest y", 1, Y, "Silverfish veins lie below this layer. Vanilla 64.").adv(),
    dec("biome_extras.jungle_vines", "Jungle vine attempts", 0.0, ATTEMPTS as f64, 0.05, "Vanilla 50. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    // -- structures
    boolean("structures.mineshaft", "Mineshafts", "Turn mineshafts (the abandoned mines under the ground) off in new chunks."),
    flt("structures.mineshaft_chance", "Mineshaft chance per chunk", 0.0, 1.0, "A number between 0 and 1. Vanilla 0.01."),
    boolean("structures.village", "Villages", "Turn villages off in new chunks. Chunks already made keep theirs."),
    int_x("structures.village_distance", "Village region size (chunks)", 1, 10_000, "Villages are placed one per region of this many chunks; must be larger than the gap. Vanilla 32."),
    int_x("structures.village_gap", "Village gap to the region edge (chunks)", 0, 1000, "The least distance in chunks from a village to the edge of its region, so two villages never touch. Vanilla 8.").adv(),
    int("structures.village_size", "Village size", 0, MAX, "The village size option. Vanilla 0."),
    boolean("structures.stronghold", "Strongholds", "Off = no strongholds (and no way to the End)."),
    Spec {
        pat: "structures.stronghold_count",
        label: "Stronghold count",
        kind: Kind::Int { lo: 1, hi: 128 },
        tip: "How many strongholds exist in a world. Vanilla 3.",
        cross: false,
        adv: false,
    },
    flt("structures.stronghold_distance", "Stronghold ring distance", 1.0, 1_000_000.0, "How far apart the stronghold rings are, in chunks: the first ring lies about this far from the middle. Vanilla 32.").adv(),
    int("structures.stronghold_spread", "Stronghold spread", 1, 1000, "How many strongholds sit in the first ring; later rings hold more. Vanilla 3.").adv(),
    boolean("structures.temple", "Temples", "Turn desert and jungle temples off in new chunks."),
    int_x("structures.temple_distance", "Temple region size (chunks)", 1, 10_000, "Temples are placed one per region of this many chunks; must be larger than the gap. Vanilla 32."),
    int_x("structures.temple_gap", "Temple gap to the region edge (chunks)", 0, 1000, "The least distance in chunks from a temple to the edge of its region, so two temples never touch. Vanilla 8.").adv(),
    boolean("structures.surface_ruins", "Surface ruins", "Rare small ruins in new chunks of grassy land: a sunken courtyard, a fallen watchtower, a well, a pillar ring. Off = none. Chunks already made keep what they have."),
    // -- terrain
    int("terrain.sea_level", "Sea level", 0, Y - 1, "Water fills air below this layer; the surface rules use it too. Vanilla 63."),
    int("terrain.octaves[]", "Noise octaves", 1, 32, "Detail of one of the seven noise sets: fewer octaves = smoother and faster. Vanilla 16, 16, 8, 4, 10, 16, 8.").adv(),
    pos("terrain.horizontal_scale", "Horizontal scale", "Stretches the terrain noise sideways: higher = more, smaller features. Vanilla 684.412.").adv(),
    pos("terrain.vertical_scale", "Vertical scale", "Stretches the terrain noise vertically. Vanilla 684.412.").adv(),
    pos("terrain.main_xz_div", "Main noise divisor (sideways)", "The main noise is sampled at the horizontal scale divided by this. Vanilla 80.").adv(),
    pos("terrain.main_y_div", "Main noise divisor (vertical)", "The main noise is sampled at the vertical scale divided by this. Vanilla 160.").adv(),
    pos("terrain.depth_scale", "Depth noise scale", "Horizontal scale of the depth noise. Vanilla 200.").adv(),
    pos("terrain.depth_div", "Depth noise divisor", "How strongly the depth noise moves the ground: higher = a weaker effect. Vanilla 8000.").adv(),
    pos("terrain.limit_div", "Limit noise divisor", "The two limit noises are divided by this. Vanilla 512.").adv(),
    pos("terrain.main_div", "Main noise blend divisor", "The main noise, divided by this, blends the two limits. Vanilla 10.").adv(),
    pos("terrain.kernel_base", "Neighbour biome weight", "Weight of a neighbouring biome in the 5x5 height blend: this divided by the distance. Vanilla 10.").adv(),
    pos("terrain.kernel_eps", "Neighbour blend softening", "Added under the square root of the distance so the centre cell has a weight. Vanilla 0.2.").adv(),
    fin("terrain.height_weight_offset", "Height weight offset", "A biome's weight is divided by its base height plus this. Vanilla 2.").adv(),
    fin("terrain.variation_mul", "Variation multiplier", "How much a biome's roughness counts: roughness = the biome's variation x this + the addition below. Vanilla 0.9.").adv(),
    fin("terrain.variation_add", "Variation addition", "Added to every biome's roughness after the multiplier, so even flat biomes get a little. Vanilla 0.1.").adv(),
    fin("terrain.height_mul", "Height multiplier", "height = (height x this - sub) / div. Vanilla 4.").adv(),
    fin("terrain.height_sub", "Height subtraction", "Taken off a biome's height before it is divided: height = (height x multiplier - this) / divisor. Vanilla 1.").adv(),
    pos("terrain.height_div", "Height divisor", "What the biome height is divided by: higher = lower ground overall. Vanilla 8.").adv(),
    fin("terrain.depth_influence", "Depth influence", "How much the depth noise moves the height. Vanilla 0.2.").adv(),
    flt("terrain.falloff", "Falloff", 0.0, 1000.0, "Stronger falloff squeezes the terrain towards the base height. Vanilla 12.").adv(),
    flt("terrain.falloff_below_mult", "Falloff below the base", 0.0, 1000.0, "The falloff below the centre is multiplied by this. Vanilla 4.").adv(),
    int("terrain.top_blend", "Top fade cells", 0, 32, "The top cells of the density grid fade to the top value. Vanilla 4.").adv(),
    fin("terrain.top_value", "Top fade value", "The density the top cells fade to; very negative = clear air above the ground. Vanilla -10.").adv(),
    int_x(
        "terrain.max_height",
        "Terrain height limit",
        128,
        YT,
        "How high the terrain can reach, in a multiple of 16, up to 512. Vanilla 128. The ground thins out over the top 32 blocks (Top fade cells x 8), so peaks at y 320 need a limit of at least 352. Above 256 only a world with a high band (tall world) uses it; a vanilla-bounds world stops at 256.",
    ),
    flt(
        "terrain.height_scale",
        "Mountain height scale",
        0.25,
        16.0,
        "How much taller the peaks of rough biomes (extreme hills) get; plains and forests keep their height. Vanilla 1; 7 reaches 300-480 blocks.",
    ),
    int("surface.snow_line", "Snow line", 0, YT - 1, "Ground at or above this layer is covered with snow. 0 = no snow line (vanilla)."),
    // -- below the bedrock (the deep band of a world with a deeper bottom, WG-D8)
    boolean("deep.enabled", "Make the deep layer", "Off = the deep band stays empty air (the world still reaches down). Only worlds whose bottom is below 0 have it."),
    boolean("deep.ruins", "Deep ruins", "Rare ruins below y 0 in new chunks: a miner's camp, a crypt, a shrine, a library. Off = none. Chunks already made keep what they have."),
    int("deep.ceiling_depth", "Underside of the bedrock: reaches down", 0, 3, "The bedrock layer at y 0 to 4 keeps its shape; under it, bedrock hangs down irregularly up to this many blocks. 0 = a flat ceiling."),
    flt("deep.ceiling_scale", "Underside: bump size", 1.0, 64.0, "How wide the bumps of the underside are, in blocks."),
    int("deep.floor_thickness", "Floor at the bottom: thickness", 1, 16, "The second bedrock floor at the bottom of the world is up to this thick (vanilla's rule, upside down: bedrock where the layer is at most a random number below this)."),
    int("deep.carvers.range", "Reach (chunks)", 2, 16, "How many chunks around a chunk a deep cave or ravine start can lie (2 or more)."),
    int("deep.carvers.lava_level", "Lava below row", 0, 127, "Carved cells below this row fill with lava. Rows count up from the bottom (y -128): 20 is y -108."),
    int("deep.carvers.max_y", "Highest carved row", 1, 127, "Carving stops at this row (counted up from y -128; 118 is y -10)."),
    Spec {
        pat: "deep.carvers.liquid",
        label: "Fills with",
        kind: Kind::Choice(FILLS),
        tip: "What the carved cells below the lava row become: lava, water (a flooded deep layer) or nothing. Extra carvers have their own fill.",
        cross: false,
        adv: false,
    },
    boolean("deep.carvers.caves.enabled", "Caves", "Turn the caves of the deep layer off to make it solid rock."),
    int("deep.carvers.caves.count_max", "Caves per start (max)", 1, 1000, "Caves per start: a random number below a random number below a random number below this."),
    dec("deep.carvers.caves.rarity", "Rarity (1 start in)", 1.0, 100_000.0, 0.1, "Only one start in this many has caves: lower = more caves. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("deep.carvers.caves.y_span", "Start height span", 1, 128, "A cave starts at a random row below a random number below this plus the offset.").adv(),
    int("deep.carvers.caves.y_off", "Start height offset", 1, 128, "Added to the random start height of a deep cave (see the start height span).").adv(),
    dec("deep.carvers.caves.room_chance", "Round room (1 cave in)", 1.0, 100_000.0, 0.1, "One cave in this many starts with a round room. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("deep.carvers.caves.extra_tunnels", "Tunnels out of a room (max)", 1, 100, "A room adds up to this many tunnels."),
    flt("deep.carvers.caves.size", "Width factor", 0.25, 3.0, "How wide the deep tunnels and rooms are compared with the default: 2 = twice as wide."),
    boolean("deep.carvers.ravines.enabled", "Ravines", "Turn the ravines of the deep layer off."),
    dec("deep.carvers.ravines.rarity", "Rarity (1 start in)", 1.0, 100_000.0, 0.1, "One start in this many has a ravine: lower = more ravines. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("deep.carvers.ravines.y_span", "Start height span", 1, 128, "A ravine starts at a random row below a random number below this plus the offset, plus the minimum.").adv(),
    int("deep.carvers.ravines.y_off", "Start height offset", 1, 128, "Added to the random start height of a deep ravine (see the start height span).").adv(),
    int("deep.carvers.ravines.y_min", "Lowest start row", 0, 127, "The lowest row a deep ravine can start at: this is added to the random start height.").adv(),
    pos("deep.carvers.ravines.height_ratio", "Height over width", "How tall the ravine's cross-section is compared with its width."),
    flt("deep.carvers.ravines.size", "Width factor", 0.25, 3.0, "How wide the deep ravines are compared with the default: 2 = twice as wide."),
    block("deep.ores[].block", "Block", "The ore block id. Veins replace stone."),
    int("deep.ores[].size", "Vein size", 1, 64, "Up to this many blocks per vein."),
    dec("deep.ores[].count", "Veins per chunk", 0.0, 1000.0, 0.05, "How many veins are tried in every chunk. Decimals are allowed: 2.5 means 2, and one more half of the time."),
    int_x("deep.ores[].min_y", "Lowest y", -128, 0, "Linear: the lowest layer (y -128 to -1). Triangular: the centre of the triangle."),
    int_x("deep.ores[].max_y", "Highest y", -128, 128, "Linear: the first layer above the range (at most 0). Triangular: the spread around the centre (1 or more)."),
    Spec {
        pat: "deep.ores[].dist",
        label: "Height distribution",
        kind: Kind::Choice(ORE_DIST),
        tip: "Linear: every layer in the range is equally likely. Triangular: most veins at the centre, fewer towards the edges.",
        cross: false,
        adv: false,
    },
    dec("deep.lava_lake_chance", "Lava lake (1 chunk in)", 0.0, CHANCE as f64, 0.1, "A lava pool in one chunk in this many, near the bottom. 0 = none. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    int("deep.lava_lake_max_y", "Lava lake: highest surface y", -120, -1, "The surface of a lava lake lies at or below this y."),
    int("deep.lava_lake_radius", "Lava lake: largest radius", 2, 12, "The widest a lava lake gets, in blocks."),
    // -- surface
    pos("surface.noise_scale", "Surface noise scale", "How fast the noise that varies the depth of the top blocks changes: higher = smaller patches. Vanilla 0.03125.").adv(),
    pos("surface.depth_div", "Surface depth divisor", "depth = noise / this + base + random x spread. Vanilla 3.").adv(),
    fin("surface.depth_base", "Surface depth base", "The usual depth of the top blocks (grass and dirt) before the noise and the spread are added. Vanilla 3.").adv(),
    flt("surface.depth_rand", "Surface depth spread", 0.0, 100.0, "How much the depth of the top blocks varies at random from column to column. Vanilla 0.25.").adv(),
    int("surface.bedrock_thickness", "Bedrock thickness", 1, 64, "Bedrock fills the layers up to a random number below this. Vanilla 5."),
    fin("surface.ice_temperature", "Freezing temperature", "Water at sea level freezes in biomes colder than this. Vanilla 0.15."),
    int("surface.shore_below", "Beach: layers below sea level", 0, 64, "The biome's own top blocks are used from this far below sea level. Vanilla 4."),
    int("surface.shore_above", "Beach: layers above sea level", 0, 64, "... up to this far above sea level. Vanilla 1."),
];

pub fn spec_for(pattern: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.pat == pattern)
}

/// The pages of the app, as the plan's Part 1 groups them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Biomes,
    Ores,
    Caves,
    Lakes,
    Decoration,
    Structures,
    Terrain,
    SeaLevel,
    /// The layer below the bedrock (WG-D8).
    Deep,
    /// The band rules and band biomes (WG-E3).
    Vertical,
    /// Custom biomes the land layer places (WG-F1).
    Surface,
}

impl Page {
    pub const ALL: [Page; 11] =
        [Page::Biomes, Page::Ores, Page::Caves, Page::Lakes, Page::Decoration, Page::Structures, Page::Terrain, Page::SeaLevel, Page::Deep, Page::Vertical, Page::Surface];

    pub fn title(self) -> &'static str {
        match self {
            Page::Biomes => "Biomes",
            Page::Ores => "Ores",
            Page::Caves => "Caves and ravines",
            Page::Lakes => "Lakes and dungeons",
            Page::Decoration => "Decoration",
            Page::Structures => "Structure spacing",
            Page::Terrain => "Terrain",
            Page::SeaLevel => "Sea level",
            Page::Deep => "Below bedrock",
            Page::Vertical => "Vertical bands",
            Page::Surface => "Surface biomes",
        }
    }

    pub fn intro(self) -> &'static str {
        match self {
            Page::Biomes => "How big the biomes are, how often each one is picked, rivers and special regions.",
            Page::Ores => "Every ore: the block, how many veins per chunk, how big and at which heights.",
            Page::Caves => "Caves and ravines: how often, how big, at which heights, where the lava starts. Start from a preset, then add large caverns, noise caves, vertical shafts, cheese caverns, noodle tunnels, layered sheets, tube networks, rifts, crystal rooms, fluid zones or a recipe of your own, with surface rules on their floors, ceilings and walls.",
            Page::Lakes => "Water and lava lakes, dungeons and springs.",
            Page::Decoration => "Trees, flowers, grass and patches: the numbers every biome shares, their heights, and the counts per biome.",
            Page::Structures => "Villages, temples, strongholds and mineshafts.",
            Page::Terrain => "The noise that shapes the land, and the surface layers on top of it.",
            Page::SeaLevel => "Where the water stands, and the beach band around it.",
            Page::Vertical => "Biomes that depend on height: rules that give a layer of the world (under y 0, the peaks above y 200 ...) its own biome with its own colours, climate, blocks, decoration and mobs.",
            Page::Surface => "New biomes for the land: a biome of your own (terrain shape, climate, colours, blocks, decoration, mobs) and where the world puts it: a weighted row of the biome pick, a rare variant like the mushroom island, or a sub-biome like the hills.",
            Page::Deep => "The layer under the bedrock of a world that reaches below y 0 (down to -128): its bedrock, caves and extra carvers (deep presets: cheese + noodles, crystal halls, lava lakes), stone mix, ores and lava. Untouched parts of it are never saved; they are made again from the seed.",
        }
    }

    pub fn sections(self) -> &'static [Section] {
        match self {
            Page::Biomes => &[
                Section::BiomeTable,
                Section::Fields("Biome size", &["layers.biome_zooms", "layers.zoom_count"]),
                Section::Fields("Rivers", &["layers.river_zoom_extra"]),
                Section::Fields("Special regions", &["layers.island_chance", "layers.snowy_chance", "layers.mushroom_chance", "layers.hills_chance"]),
                Section::Fields("Cold regions", &["layers.cold_keep", "layers.cold_fallback"]),
            ],
            Page::Ores => &[Section::Ores],
            Page::Caves => &[
                Section::CavePreset(false),
                Section::Fields("Caves and ravines", &["carvers.range", "carvers.lava_level", "carvers.max_y", "carvers.liquid"]),
                Section::Fields("Caves", &["carvers.caves.*"]),
                Section::Fields("Ravines", &["carvers.ravines.*"]),
                Section::ExtraCarvers(false),
            ],
            Page::Lakes => &[
                Section::Fields("Water lakes", &["features.water_lake_*"]),
                Section::Fields("Lava lakes", &["features.lava_lake_*"]),
                Section::Fields("Dungeons", &["features.dungeon_*"]),
                Section::Fields("Springs", &["features.water_spring.*", "features.lava_spring.*"]),
            ],
            Page::Decoration => &[
                Section::Fields(
                    "Shared rules",
                    &[
                        "decoration.sand_size",
                        "decoration.clay_size",
                        "decoration.gravel_*",
                        "decoration.extra_*",
                        "decoration.second_flower_chance",
                        "decoration.pumpkin_chance",
                        "decoration.*_mushroom_chance",
                    ],
                ),
                Section::Fields("Heights", &["decoration.*_y.*"]),
                Section::Decorators,
                Section::Fields("Biome extras", &["biome_extras.*"]),
            ],
            Page::Structures => &[Section::Fields("Structures", &["structures.*"])],
            Page::Terrain => &[
                Section::Fields(
                    "Noise scales",
                    &["terrain.horizontal_scale", "terrain.vertical_scale", "terrain.main_xz_div", "terrain.main_y_div", "terrain.depth_scale", "terrain.depth_div", "terrain.limit_div", "terrain.main_div"],
                ),
                Section::Fields("Noise detail", &["terrain.octaves[]"]),
                Section::Fields(
                    "Heights and biome blend",
                    &["terrain.kernel_*", "terrain.height_weight_offset", "terrain.height_mul", "terrain.height_sub", "terrain.height_div", "terrain.variation_*", "terrain.depth_influence"],
                ),
                Section::Fields("Density", &["terrain.falloff*", "terrain.top_*"]),
                Section::Fields("Tall terrain", &["terrain.max_height", "terrain.height_scale", "surface.snow_line"]),
                Section::Fields("Surface layers", &["surface.noise_scale", "surface.depth_*", "surface.bedrock_thickness", "surface.ice_temperature"]),
            ],
            Page::SeaLevel => &[Section::Fields("Sea level", &["terrain.sea_level", "surface.shore_*"])],
            Page::Deep => &[
                Section::Fields("Deep layer", &["deep.enabled", "deep.ruins"]),
                Section::Fields("Bedrock", &["deep.ceiling_*", "deep.floor_*"]),
                Section::CavePreset(true),
                Section::Fields("Caves and ravines", &["deep.carvers.range", "deep.carvers.lava_level", "deep.carvers.max_y", "deep.carvers.liquid"]),
                Section::Fields("Caves", &["deep.carvers.caves.*"]),
                Section::Fields("Ravines", &["deep.carvers.ravines.*"]),
                Section::ExtraCarvers(true),
                Section::StoneMix,
                Section::DeepOres,
                Section::Fields("Lava lakes", &["deep.lava_lake_*"]),
            ],
            Page::Vertical => &[Section::Bands, Section::BandBiomes],
            Page::Surface => &[Section::SurfaceBiomes, Section::Placement],
        }
    }
}

/// A block of a page.
#[derive(Clone, Copy, Debug)]
pub enum Section {
    /// Plain rows: the specs whose pattern matches one of the globs (`*` matches any text).
    Fields(&'static str, &'static [&'static str]),
    /// The land layer's weighted biome list.
    BiomeTable,
    /// The ore list.
    Ores,
    /// The deep band's ore list (`deep.ores`).
    DeepOres,
    /// The cave presets (WG-F6): a dropdown that replaces the page's carver config (`deep` = the deep band's).
    CavePreset(bool),
    /// The extra carvers (`carvers.extra` / `deep.carvers.extra`, WG-F6): its own list editor, no generated rows.
    ExtraCarvers(bool),
    /// The deep band's stone mix (`deep.stone_mix`, WG-F6): its own list editor.
    StoneMix,
    /// The per-biome decoration counts.
    Decorators,
    /// The vertical biome rules (`bands`, WG-E3): its own editor, no generated rows.
    Bands,
    /// The band biome definitions (`band_biomes`, WG-E3).
    BandBiomes,
    /// The same definitions as the surface page edits them (WG-F1): the E3 editor with the terrain shape and a button for a new surface biome.
    SurfaceBiomes,
    /// Where the layer stack places custom biomes (`layers.placements`, `layers.rare_variants`, `layers.sub_biomes`, WG-F1).
    Placement,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Fields(t, _) => t,
            Section::BiomeTable => "Biome rarity",
            Section::Ores => "Ores",
            Section::DeepOres => "Deep ores",
            Section::CavePreset(_) => "Preset",
            Section::ExtraCarvers(false) => "Extra carvers",
            Section::ExtraCarvers(true) => "Extra deep carvers",
            Section::StoneMix => "Stone mix",
            Section::Decorators => "Counts per biome",
            Section::Bands => "Rules",
            Section::BandBiomes => "Band biomes",
            Section::SurfaceBiomes => "Biomes",
            Section::Placement => "Placement",
        }
    }

    /// Whether the spec pattern belongs to this section.
    pub fn covers(self, pattern: &str) -> bool {
        match self {
            Section::Fields(_, globs) => globs.iter().any(|g| glob(g, pattern)),
            Section::BiomeTable => pattern.starts_with("layers.biome_table["),
            Section::Ores => pattern.starts_with("ores["),
            Section::DeepOres => pattern.starts_with("deep.ores["),
            Section::CavePreset(_) => false,
            Section::ExtraCarvers(false) => pattern.starts_with("carvers.extra["),
            Section::ExtraCarvers(true) => pattern.starts_with("deep.carvers.extra["),
            Section::StoneMix => pattern.starts_with("deep.stone_mix["),
            Section::Decorators => pattern.starts_with("decorators["),
            Section::Bands => pattern.starts_with("bands["),
            Section::BandBiomes => pattern.starts_with("band_biomes["),
            // (the biomes themselves belong to the vertical page's section, the first that covers them)
            Section::SurfaceBiomes => false,
            Section::Placement => pattern.starts_with("layers.placements[") || pattern.starts_with("layers.rare_variants[") || pattern.starts_with("layers.sub_biomes["),
        }
    }
}

/// `*` matches any run of characters (also none).
pub fn glob(pat: &str, text: &str) -> bool {
    match pat.split_once('*') {
        None => pat == text,
        Some((head, tail)) => {
            let Some(rest) = text.strip_prefix(head) else { return false };
            (0..=rest.len()).filter(|&i| rest.is_char_boundary(i)).any(|i| glob(tail, &rest[i..]))
        }
    }
}

/// The page and section of a spec pattern.
pub fn locate(pattern: &str) -> Option<(Page, usize)> {
    Page::ALL.into_iter().find_map(|p| p.sections().iter().position(|s| s.covers(pattern)).map(|i| (p, i)))
}

/// One value of a document.
#[derive(Clone, Debug)]
pub struct Inst {
    pub path: String,
    pub pattern: String,
    /// The indexes in the path, outermost first.
    pub idx: Vec<usize>,
    pub spec: Option<&'static Spec>,
}

impl Inst {
    /// The row label: the spec's, with the octave's name for `terrain.octaves[]`.
    pub fn label(&self) -> String {
        match (self.spec, self.pattern.as_str()) {
            (Some(s), "terrain.octaves[]") => format!("{}: {}", s.label, OCTAVE_NAMES.get(self.idx[0]).copied().unwrap_or("?")),
            (Some(s), _) => s.label.to_string(),
            (None, _) => self.path.clone(),
        }
    }
}

/// `path` with its first `[n]` turned into `[]` (the key of the spec table).
pub fn pattern_of(path: &str) -> String {
    match path.find('[') {
        Some(open) => match path[open..].find(']') {
            Some(close) => format!("{}[]{}", &path[..open], &path[open + close + 1..]),
            None => path.to_string(),
        },
        None => path.to_string(),
    }
}

fn indexes_of(path: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut rest = path;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else { break };
        if let Ok(n) = rest[open + 1..open + close].parse() {
            out.push(n);
        }
        rest = &rest[open + close + 1..];
    }
    out
}

/// The per-biome lake chances of `decorators[]`. They are absent from a document while a biome follows the world-wide value, so
/// they are not in [`SPECS`] (which holds a spec per value of the vanilla document); the Decoration page draws them itself.
pub const BIOME_LAKE_ROWS: [Spec; 2] = [
    dec("decorators[].water_lake_chance", "Water lake (1 chunk in)", 0.0, CHANCE as f64, 0.1, "A water lake is tried in one chunk of this biome in this many. 0 = none, 1 = every chunk. Empty = the world value (Lakes & dungeons), which keeps vanilla's no water lakes in deserts. A number here also allows lakes in a desert. Decimals are allowed: 2.5 means a chance of 2 in 5."),
    dec("decorators[].lava_lake_chance", "Lava lake (1 chunk in)", 0.0, CHANCE as f64, 0.1, "A lava lake is tried in one chunk of this biome in this many. 0 = none, 1 = every chunk. Empty = the world value (Lakes & dungeons). Decimals are allowed: 2.5 means a chance of 2 in 5."),
];

/// Studio audit C: the per-biome cave and ravine amounts of `decorators[]` (a custom biome has the same keys in its `decorator`). Absent
/// while a biome has the world's caves, so they are not in [`SPECS`]; the Decoration page and the biome editor draw them.
pub const BIOME_CARVE_ROWS: [Spec; 2] = [
    dec("decorators[].cave_amount", "Cave amount", 0.0, mc_worldgen_config::MAX_CARVE_AMOUNT, 0.05, "How many of the world's caves (Caves and ravines page) this biome has: 1 = the same, 0 = none, 0.5 = half of the cave systems, 2 = twice as many (at most 4). Empty = the world's caves. A cave that runs into a biome with fewer caves stops at its border."),
    dec("decorators[].ravine_amount", "Ravine amount", 0.0, mc_worldgen_config::MAX_CARVE_AMOUNT, 0.05, "How many of the world's ravines (Caves and ravines page) this biome has: 1 = the same, 0 = none, 0.5 = half, 2 = twice as many (at most 4). Empty = the world's ravines. A ravine that runs into a biome with fewer ravines stops at its border."),
];

/// Studio audit C: the tooltip of the per-biome surface ruins switch (`decorators[].surface_ruins`; absent = the ruins' own biome lists).
pub const RUINS_TIP: &str = "Whether the rare small ruins (a sunken courtyard, a fallen watchtower, a well, a pillar ring) may start in this biome. Default: the ruins' own rule (grassy vanilla land, never your own biomes). The world's Surface ruins switch (Structures page) still has to be on.";

/// Every value (the leaves of the JSON) of the document, in the order of the spec table, then of the document.
pub fn instances(doc: &Value) -> Vec<Inst> {
    fn walk(v: &Value, path: String, out: &mut Vec<Inst>) {
        match v {
            Value::Object(m) => {
                for (k, child) in m {
                    walk(child, if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out);
                }
            }
            Value::Array(a) => {
                for (i, child) in a.iter().enumerate() {
                    walk(child, format!("{path}[{i}]"), out);
                }
            }
            _ => {
                let pattern = pattern_of(&path);
                out.push(Inst { spec: spec_for(&pattern), idx: indexes_of(&path), path, pattern });
            }
        }
    }
    let mut out = Vec::new();
    walk(doc, String::new(), &mut out);
    let order = |i: &Inst| SPECS.iter().position(|s| s.pat == i.pattern).unwrap_or(usize::MAX);
    out.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| a.idx.cmp(&b.idx)));
    out
}

/// The vanilla biome names by id.
pub const BIOME_NAMES: [&str; 23] = [
    "Ocean",
    "Plains",
    "Desert",
    "Extreme Hills",
    "Forest",
    "Taiga",
    "Swampland",
    "River",
    "Hell",
    "Sky",
    "Frozen Ocean",
    "Frozen River",
    "Ice Plains",
    "Ice Mountains",
    "Mushroom Island",
    "Mushroom Island Shore",
    "Beach",
    "Desert Hills",
    "Forest Hills",
    "Taiga Hills",
    "Extreme Hills Edge",
    "Jungle",
    "Jungle Hills",
];

pub fn biome_name(id: i64) -> String {
    usize::try_from(id).ok().and_then(|i| BIOME_NAMES.get(i)).map_or_else(|| format!("Custom biome {id}"), |n| (*n).to_string())
}

/// Names of the blocks the vanilla config uses (and a few likely ones).
pub fn block_name(id: i64) -> String {
    let name = match id {
        1 => "Stone",
        2 => "Grass",
        3 => "Dirt",
        4 => "Cobblestone",
        12 => "Sand",
        13 => "Gravel",
        14 => "Gold ore",
        15 => "Iron ore",
        16 => "Coal ore",
        21 => "Lapis lazuli ore",
        56 => "Diamond ore",
        73 => "Redstone ore",
        82 => "Clay",
        97 => "Monster egg",
        129 => "Emerald ore",
        // the backports' blocks (200..=231: packed ice is 219)
        _ => match i32::try_from(id).ok().and_then(mc_core::bp_ext::blocks::display_name) {
            Some(n) => n,
            None => return format!("Block {id}"),
        },
    };
    name.to_string()
}

/// [`block_name`] of a block with its metadata: dirt 3:1 is coarse dirt (`bp_coarse_dirt`); any other metadata keeps the block's name.
pub fn block_name_meta(id: i64, meta: i64) -> String {
    if id == 3 && meta == 1 {
        "Coarse Dirt".to_string()
    } else {
        block_name(id)
    }
}

/// A short label for a value, for the "vanilla" column.
pub fn show_value(spec: Option<&Spec>, v: &Value) -> String {
    match (spec.map(|s| s.kind), v) {
        (Some(Kind::Biome), Value::Number(n)) => n.as_i64().map(biome_name).unwrap_or_default(),
        (Some(Kind::Block), Value::Number(n)) => n.as_i64().map(block_name).unwrap_or_default(),
        (Some(Kind::Choice(opts)), Value::String(s)) => opts.iter().find(|o| o.0 == s).map_or(s.clone(), |o| o.1.to_string()),
        (_, Value::Bool(b)) => if *b { "on" } else { "off" }.to_string(),
        (_, Value::String(s)) => s.clone(),
        (_, other) => other.to_string(),
    }
}

/// The unit a value is measured in: shown after the control and in the row's tooltip. Never empty (a plain count says what it counts,
/// a dimensionless number says "number"). Worked out from the kind and the label so a new spec gets one without a second table.
#[cfg_attr(not(test), allow(dead_code))]
pub fn unit_of(spec: &Spec) -> &'static str {
    unit_for(spec.label, spec.kind)
}

/// [`unit_of`] for a control that has no spec (the list editors name their rows themselves).
pub fn unit_for(label: &str, kind: Kind) -> &'static str {
    match kind {
        Kind::Bool => return "on / off",
        Kind::Choice(_) => return "choice",
        Kind::Biome => return "biome",
        Kind::Block => return "block id",
        Kind::ReadOnly => return "name",
        _ => {}
    }
    let l = label.to_ascii_lowercase();
    let words: Vec<&str> = l.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    if l.ends_with(" in)") {
        "1 in N"
    } else if has("zooms") {
        "zooms"
    } else if has("chunks") && !l.contains("per chunk") {
        "chunks"
    } else if l.contains("spawn weight") {
        "x attempts"
    } else if has("multiplier") {
        "x (times)"
    } else if has("resistance") || (has("elite") && has("chance")) {
        "0 to 1"
    } else if l.contains("per chunk") || has("attempts") {
        "per chunk"
    } else if has("y") || has("height") || has("level") {
        "y (layer)"
    } else if has("thickness") || has("layers") {
        "layers"
    } else if has("size") || has("radius") {
        "blocks"
    } else if has("weight") {
        "weight"
    } else if has("factor") || has("scale") || has("divisor") || has("ratio") {
        "factor"
    } else if has("temperature") {
        "temperature"
    } else if matches!(kind, Kind::Int { .. }) {
        "whole number"
    } else {
        "number"
    }
}

/// Whether the unit says something worth printing after the control (a bare "number" does not).
pub fn unit_is_shown(unit: &str) -> bool {
    !matches!(unit, "number" | "whole number" | "on / off" | "choice" | "biome" | "block id" | "name")
}

/// What an edit of the value does to the preview: the first sentence of its page's wiring text ("Shown in the seed map ... and the 3D view").
pub fn effect_of(pattern: &str) -> &'static str {
    let Some((page, _)) = locate(pattern) else { return "" };
    let text = page.wiring().text;
    match text.find(". ") {
        Some(i) => &text[..=i],
        None => text,
    }
}

/// The tooltip of a whole row: what the value does, then vanilla value, range, unit and what the preview redoes.
pub fn row_tip(spec: &Spec, vanilla: Option<&Value>) -> String {
    let mut t = loose_tip(spec.label, spec.tip, spec.kind, vanilla.map(|v| show_value(Some(spec), v)));
    let effect = effect_of(spec.pat);
    if !effect.is_empty() {
        t.push_str("\nPreview: ");
        t.push_str(effect);
    }
    if spec.adv {
        t.push_str("\nSetting: ");
        t.push_str(spec.pat);
    }
    t
}

/// The tooltip of a control without a spec: the text, then the vanilla value (when known), the range and the unit.
pub fn loose_tip(label: &str, tip: &str, kind: Kind, vanilla: Option<String>) -> String {
    let mut t = tip.to_string();
    let mut facts = Vec::new();
    if let Some(v) = vanilla {
        facts.push(format!("Vanilla: {v}"));
    }
    let range = range_text(kind);
    if !range.is_empty() {
        facts.push(format!("Range: {range}"));
    }
    facts.push(format!("Unit: {}", unit_for(label, kind)));
    t.push_str("\n\n");
    t.push_str(&facts.join("   "));
    t
}

/// The range of a control as text for the row.
pub fn range_text(kind: Kind) -> String {
    match kind {
        Kind::Int { lo, hi } if lo == NONE && hi == MAX => "any whole number".into(),
        Kind::Int { lo, hi } if lo == NONE => format!("up to {hi}"),
        Kind::Int { lo, hi } if hi == MAX => format!("{lo} or more"),
        Kind::Int { lo, hi } => format!("{lo} to {hi}"),
        Kind::Dec { lo, hi, .. } => range_text(Kind::Float { lo, hi, open_lo: false }),
        Kind::Float { lo, hi, open_lo } => {
            let (lo_f, hi_f) = (lo.is_finite(), hi.is_finite());
            match (lo_f, hi_f) {
                (false, false) => "any number".into(),
                (true, false) if open_lo => format!("more than {lo}"),
                (true, false) => format!("{lo} or more"),
                (true, true) if open_lo => format!("more than {lo}, up to {hi}"),
                (true, true) => format!("{lo} to {hi}"),
                (false, true) => format!("up to {hi}"),
            }
        }
        Kind::Biome => "a biome".into(),
        Kind::Block => "1 to 159, 170 to 173 or a backport block (200 to 219)".into(),
        Kind::Bool | Kind::Choice(_) | Kind::ReadOnly => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{gen_value, set};
    use mc_worldgen_config::{validate, GenConfig, Issue};
    use serde_json::json;
    use std::collections::BTreeSet;

    fn vanilla_doc() -> Value {
        gen_value(&GenConfig::default())
    }

    /// Whether an issue concerns the value: its own path, a parent of it, or (for values checked together with a sibling) any
    /// issue inside the same object.
    fn touches(issues: &[Issue], path: &str, cross: bool) -> bool {
        let parent = path.rsplit_once('.').map_or("", |p| p.0);
        issues.iter().any(|i| {
            path == i.path
                || path.strip_prefix(i.path.as_str()).is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
                || (cross && i.path.starts_with(parent))
        })
    }

    /// The config after setting `path`, or None when the value does not even fit the type.
    fn with(doc: &Value, path: &str, v: Value) -> Option<GenConfig> {
        let mut d = doc.clone();
        set(&mut d, path, v).unwrap();
        serde_json::from_value(d).ok()
    }

    /// The per-biome lake chances are absent while unset, so they have no `SPECS` row; their ranges match the validator all the same.
    #[test]
    fn the_biome_lake_rows_match_the_validator_and_an_empty_one_is_absent() {
        let doc = vanilla_doc();
        assert!(crate::model::get(&doc, "decorators[4].water_lake_chance").is_none(), "unset = no key in the document");
        for s in &BIOME_LAKE_ROWS {
            let path = s.pat.replace("[]", "[4]");
            let Kind::Dec { lo, hi, .. } = s.kind else { panic!("a decimal row") };
            let accepted = |v: Value| with(&doc, &path, v).is_some_and(|c| !touches(&validate(&c), &path, false));
            let refused = |v: Value| with(&doc, &path, v).is_none_or(|c| touches(&validate(&c), &path, false));
            assert!(accepted(json!(lo)) && accepted(json!(hi)) && accepted(json!(2.5)), "{path}");
            assert!(refused(json!(lo - 1.0)) && refused(json!(hi + 1.0)) && refused(json!(0.5)), "{path}");
            assert!(accepted(Value::Null), "{path}: null is unset");
            assert!(s.tip.contains("0 = none") && !s.label.is_empty());
        }
    }

    /// Studio audit C: the per-biome cave and ravine amounts take 0 to 4 like the validator, and an empty one is absent (the world's).
    #[test]
    fn the_biome_carve_rows_match_the_validator_and_an_empty_one_is_absent() {
        let doc = vanilla_doc();
        for s in &BIOME_CARVE_ROWS {
            let path = s.pat.replace("[]", "[4]");
            assert!(crate::model::get(&doc, &path).is_none(), "unset = no key in the document");
            let Kind::Dec { lo, hi, .. } = s.kind else { panic!("a decimal row") };
            assert_eq!((lo, hi), (0.0, mc_worldgen_config::MAX_CARVE_AMOUNT));
            let accepted = |v: Value| with(&doc, &path, v).is_some_and(|c| !touches(&validate(&c), &path, false));
            let refused = |v: Value| with(&doc, &path, v).is_none_or(|c| touches(&validate(&c), &path, false));
            assert!(accepted(json!(lo)) && accepted(json!(hi)) && accepted(json!(0.5)) && accepted(json!(2.5)), "{path}");
            assert!(refused(json!(lo - 0.5)) && refused(json!(hi + 0.5)), "{path}");
            assert!(accepted(Value::Null), "{path}: null is unset");
            assert!(s.tip.contains("0 = none") && s.tip.contains("Empty = the world") && !s.label.is_empty());
        }
        assert!(RUINS_TIP.contains("Structures page"));
    }

    /// The ruins are worldgen options (2026-11-15): off in a plain config, a checkbox each (Structures page, Deep page), and they round-trip.
    #[test]
    fn the_ruins_flags_are_off_by_default_and_round_trip_through_the_editor() {
        let doc = vanilla_doc();
        assert_eq!(crate::model::get(&doc, "structures.surface_ruins"), Some(&Value::Bool(false)));
        assert_eq!(crate::model::get(&doc, "deep.ruins"), Some(&Value::Bool(false)));
        assert!(matches!(locate("structures.surface_ruins"), Some((Page::Structures, _))));
        assert!(matches!(locate("deep.ruins"), Some((Page::Deep, _))));
        for path in ["structures.surface_ruins", "deep.ruins"] {
            assert!(matches!(spec_for(path).unwrap().kind, Kind::Bool), "{path} is a checkbox");
            let cfg = with(&doc, path, Value::Bool(true)).expect("a bool fits");
            let back = serde_json::to_value(&cfg).unwrap();
            assert_eq!(crate::model::get(&back, path), Some(&Value::Bool(true)));
        }
        let cfg = with(&doc, "structures.surface_ruins", Value::Bool(true)).unwrap();
        assert!(cfg.structures.surface_ruins && !cfg.deep.ruins);
    }

    #[test]
    fn every_field_has_a_control() {
        let doc = vanilla_doc();
        let insts = instances(&doc);
        assert!(insts.len() > 300, "{} values", insts.len());
        let mut missing = BTreeSet::new();
        let mut nowhere = BTreeSet::new();
        for i in &insts {
            if i.spec.is_none() {
                missing.insert(i.pattern.clone());
            }
            if locate(&i.pattern).is_none() {
                nowhere.insert(i.pattern.clone());
            }
        }
        assert!(missing.is_empty(), "values without a control (add a Spec): {missing:?}");
        assert!(nowhere.is_empty(), "values on no page (add them to a Section): {nowhere:?}");
        // and no control for a value that does not exist (a renamed or removed field)
        let patterns: BTreeSet<_> = insts.iter().map(|i| i.pattern.as_str()).collect();
        for s in SPECS {
            assert!(patterns.contains(s.pat), "spec {} has no value in a GenConfig", s.pat);
        }
    }

    /// ST-1: no field without a tooltip and a unit, and the tooltip of a row says the vanilla value, range, unit.
    #[test]
    fn every_field_has_a_tooltip_and_a_unit() {
        let doc = vanilla_doc();
        for s in SPECS {
            assert!(s.tip.trim().len() >= 8, "{} has no real tooltip", s.pat);
            assert!(!unit_of(s).is_empty(), "{} has no unit", s.pat);
            let vanilla = crate::model::get(&doc, &s.pat.replace("[]", "[0]"));
            let tip = row_tip(s, vanilla);
            assert!(tip.starts_with(s.tip) && tip.contains("Unit: "), "{}: {tip}", s.pat);
        }
        let by = |pat: &str| unit_of(spec_for(pat).unwrap());
        assert_eq!(by("terrain.sea_level"), "y (layer)");
        assert_eq!(by("ores[].size"), "blocks");
        assert_eq!(by("layers.hills_chance"), "1 in N");
        assert_eq!(by("carvers.range"), "chunks");
        assert_eq!(by("ores[].count"), "per chunk");
        assert_eq!(by("carvers.caves.enabled"), "on / off");
        assert!(row_tip(spec_for("terrain.sea_level").unwrap(), Some(&serde_json::json!(63))).contains("Vanilla: 63"));
    }

    #[test]
    fn every_value_is_on_exactly_one_section_and_specs_are_unique() {
        for s in SPECS {
            let n = Page::ALL.iter().flat_map(|p| p.sections().iter()).filter(|sec| sec.covers(s.pat)).count();
            assert_eq!(n, 1, "{} is on {n} sections", s.pat);
            assert_eq!(SPECS.iter().filter(|o| o.pat == s.pat).count(), 1, "{} twice", s.pat);
            assert!(!s.tip.is_empty() && !s.label.is_empty());
        }
    }

    #[test]
    fn every_page_has_rows_and_sections_cover_something() {
        let doc = vanilla_doc();
        let insts = instances(&doc);
        for page in Page::ALL {
            assert!(!page.intro().is_empty());
            for (n, sec) in page.sections().iter().enumerate() {
                // (the vertical biome lists and the cave builder's lists are empty in vanilla: their rows come from the entries the user adds)
                if matches!(sec, Section::Bands | Section::BandBiomes | Section::SurfaceBiomes | Section::Placement | Section::CavePreset(_) | Section::ExtraCarvers(_) | Section::StoneMix) {
                    continue;
                }
                assert!(insts.iter().any(|i| sec.covers(&i.pattern)), "{} section {n} ({}) is empty", page.title(), sec.title());
            }
        }
    }

    #[test]
    fn vanilla_values_sit_inside_their_ranges() {
        let doc = vanilla_doc();
        for i in instances(&doc) {
            let v = crate::model::get(&doc, &i.path).unwrap();
            let kind = match i.spec.unwrap().kind {
                Kind::Dec { lo, hi, .. } => Kind::Float { lo, hi, open_lo: false },
                k => k,
            };
            match (kind, v) {
                (Kind::Int { lo, hi }, v) => {
                    let n = v.as_i64().unwrap_or_else(|| panic!("{} is not whole: {v}", i.path));
                    assert!(n >= lo as i64 && n <= hi as i64, "{} = {n} outside {lo}..{hi}", i.path);
                }
                (Kind::Float { lo, hi, open_lo }, v) => {
                    let n = v.as_f64().unwrap_or_else(|| panic!("{} is not a number: {v}", i.path));
                    assert!((if open_lo { n > lo } else { n >= lo }) && n <= hi, "{} = {n} outside its range", i.path);
                }
                (Kind::Bool, v) => assert!(v.is_boolean(), "{}", i.path),
                (Kind::Choice(opts), Value::String(s)) => assert!(opts.iter().any(|o| o.0 == s), "{} = {s}", i.path),
                (Kind::Biome, v) => assert!(v.as_i64().is_some_and(|n| (0..=22).contains(&n)), "{}", i.path),
                (Kind::Block, v) => assert!(v.as_i64().is_some_and(|n| mc_worldgen_config::is_generatable_block(n as i32)), "{}", i.path),
                (Kind::ReadOnly, _) => {}
                (k, v) => panic!("{}: {k:?} for {v}", i.path),
            }
        }
    }

    /// The range a control states is the range the validator enforces: the bounds are accepted, one step outside is refused
    /// (values checked together with another one are only probed outside, where the refusal is certain).
    #[test]
    fn ranges_match_the_validator() {
        let doc = vanilla_doc();
        let mut probed = 0;
        for i in instances(&doc) {
            let spec = i.spec.unwrap();
            let accepted = |v: Value| with(&doc, &i.path, v).is_some_and(|c| !touches(&validate(&c), &i.path, false));
            let refused = |v: Value| with(&doc, &i.path, v).is_none_or(|c| touches(&validate(&c), &i.path, spec.cross));
            let kind = match spec.kind {
                Kind::Dec { lo, hi, .. } => Kind::Float { lo, hi, open_lo: false },
                k => k,
            };
            let dec = matches!(spec.kind, Kind::Dec { .. });
            match kind {
                Kind::Int { lo, hi } => {
                    if lo != i32::MIN {
                        assert!(refused(json!(lo as i64 - 1)), "{}: {} should be refused", i.path, lo as i64 - 1);
                        assert!(spec.cross || accepted(json!(lo)), "{}: lowest value {lo} should be accepted", i.path);
                        probed += 1;
                    }
                    if hi != i32::MAX {
                        assert!(refused(json!(hi as i64 + 1)), "{}: {} should be refused", i.path, hi as i64 + 1);
                        assert!(spec.cross || accepted(json!(hi)), "{}: highest value {hi} should be accepted", i.path);
                        probed += 1;
                    }
                }
                Kind::Float { lo, hi, open_lo } => {
                    if lo.is_finite() {
                        let below = if open_lo { lo } else { lo - 1.0 };
                        assert!(refused(json!(below)), "{}: {below} should be refused", i.path);
                        let first = if open_lo { lo + 0.001 } else { lo };
                        assert!(accepted(json!(first)), "{}: {first} should be accepted", i.path);
                        probed += 1;
                    }
                    if hi.is_finite() {
                        assert!(refused(json!(hi + 1.0)), "{}: {} should be refused", i.path, hi + 1.0);
                        assert!((dec && spec.cross) || accepted(json!(hi)), "{}: {hi} should be accepted", i.path);
                        probed += 1;
                    }
                    if lo.is_infinite() && hi.is_infinite() {
                        // no bound: any finite number passes (the control never produces a non-finite one)
                        assert!(accepted(json!(-12345.5)) && accepted(json!(12345.5)), "{}", i.path);
                    }
                }
                Kind::Biome => {
                    assert!(refused(json!(23)) && refused(json!(-1)), "{}", i.path);
                    assert!(accepted(json!(0)) && accepted(json!(22)), "{}", i.path);
                    probed += 1;
                }
                Kind::Block => {
                    assert!(refused(json!(0)) && refused(json!(160)) && refused(json!(174)) && refused(json!(4096)), "{}", i.path);
                    assert!(accepted(json!(1)) && accepted(json!(159)) && accepted(json!(170)) && accepted(json!(173)), "{}", i.path);
                    probed += 1;
                }
                Kind::Bool | Kind::Choice(_) | Kind::ReadOnly | Kind::Dec { .. } => {}
            }
        }
        assert!(probed > 200, "only {probed} bounds probed");
    }

    #[test]
    fn choices_are_what_serde_accepts() {
        let doc = vanilla_doc();
        for s in SPECS {
            if let Kind::Choice(opts) = s.kind {
                let i = instances(&doc).into_iter().find(|i| i.pattern == s.pat).unwrap();
                for (value, label) in opts {
                    assert!(!label.is_empty());
                    assert!(with(&doc, &i.path, json!(value)).is_some(), "{}: {value} is not accepted", s.pat);
                }
                assert!(with(&doc, &i.path, json!("nonsense")).is_none());
            }
        }
    }

    #[test]
    fn patterns_indexes_and_globs() {
        assert_eq!(pattern_of("ores[12].size"), "ores[].size");
        assert_eq!(pattern_of("layers.biome_table[3][1]"), "layers.biome_table[][1]");
        assert_eq!(pattern_of("terrain.octaves[6]"), "terrain.octaves[]");
        assert_eq!(pattern_of("terrain.sea_level"), "terrain.sea_level");
        assert_eq!(indexes_of("layers.biome_table[3][1]"), vec![3, 1]);
        assert!(glob("carvers.caves.*", "carvers.caves.rarity"));
        assert!(glob("decoration.*_y.*", "decoration.flower_y.min"));
        assert!(!glob("decoration.*_y.*", "decoration.sand_size"));
        assert!(glob("terrain.falloff*", "terrain.falloff_below_mult"));
        assert!(!glob("a.b", "a.bc"));
        let doc = vanilla_doc();
        let ores: Vec<_> = instances(&doc).into_iter().filter(|i| i.pattern.starts_with("ores[")).collect();
        assert_eq!(ores.len(), 8 * 6);
        assert_eq!(ores[0].path, "ores[0].block");
        let oct: Vec<_> = instances(&doc).into_iter().filter(|i| i.pattern == "terrain.octaves[]").collect();
        assert_eq!(oct.len(), 7);
        assert_eq!(oct[3].label(), "Noise octaves: Surface");
    }

    #[test]
    fn names_and_labels() {
        assert_eq!(biome_name(3), "Extreme Hills");
        assert_eq!(biome_name(40), "Custom biome 40");
        assert_eq!(biome_name(-1), "Custom biome -1");
        assert_eq!(block_name(56), "Diamond ore");
        assert_eq!(block_name(999), "Block 999");
        assert_eq!((block_name(219).as_str(), block_name(200).as_str(), block_name(213).as_str()), ("Packed Ice", "Stonecutter", "Block 213"));
        assert_eq!((block_name_meta(3, 1).as_str(), block_name_meta(3, 0).as_str(), block_name_meta(2, 1).as_str()), ("Coarse Dirt", "Dirt", "Grass"));
        assert_eq!(range_text(Kind::Int { lo: 0, hi: 255 }), "0 to 255");
        assert_eq!(range_text(Kind::Int { lo: i32::MIN, hi: 10_000 }), "up to 10000");
        assert_eq!(range_text(Kind::Float { lo: 0.0, hi: f64::INFINITY, open_lo: true }), "more than 0");
        let sea = spec_for("terrain.sea_level");
        assert_eq!(show_value(sea, &json!(63)), "63");
        assert_eq!(show_value(spec_for("ores[].dist"), &json!("triangular")), "Triangular");
        assert_eq!(show_value(spec_for("carvers.caves.enabled"), &json!(true)), "on");
    }

    /// ST-ONBOARD, the label audit: every row has a short plain label (no setting names, no underscores) and a tooltip that says what the row does,
    /// not just the vanilla value; the jargon sits behind the Advanced fold and its tooltip names the setting.
    #[test]
    fn labels_are_plain_tips_say_something_and_jargon_is_advanced() {
        for s in SPECS {
            let l = s.label;
            assert!(l.len() <= 42, "{}: label too long: {l}", s.pat);
            assert!(l.chars().next().is_some_and(char::is_uppercase), "{}: label starts in lower case: {l}", s.pat);
            assert!(!l.contains(['_', '.', '[', ']', '=']), "{}: label looks like a setting name: {l}", s.pat);
            let words = s.tip.split_whitespace().count();
            assert!(words >= 4, "{}: tip says too little: {}", s.pat, s.tip);
            assert!(!(s.tip.starts_with("Vanilla ") && words <= 3), "{}: tip is only the vanilla value", s.pat);
            let tip = row_tip(s, None);
            assert_eq!(tip.contains("Setting: "), s.adv, "{}: only an Advanced row names its setting", s.pat);
            assert!(!s.adv || tip.contains(s.pat), "{}", s.pat);
        }
        let adv = SPECS.iter().filter(|s| s.adv).count();
        assert!(adv >= 40 && adv * 2 < SPECS.len(), "{adv} advanced rows of {}", SPECS.len());
        // the knobs a newcomer reaches for first stay in the open
        for pat in ["terrain.sea_level", "terrain.max_height", "terrain.height_scale", "surface.snow_line", "layers.zoom_count", "carvers.caves.enabled", "ores[].size", "ores[].count"] {
            assert!(!spec_for(pat).unwrap().adv, "{pat} must not be Advanced");
        }
        // the plain words of the page are what the unit code reads
        assert!(SPECS.iter().filter(|s| s.adv).all(|s| !unit_of(s).is_empty()));
    }
}
