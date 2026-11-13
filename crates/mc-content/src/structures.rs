//! The `structures` section of a pack (ST-4): `structures/<name>.schematic` (an MCEdit schematic, kept exactly as imported) and
//! `structures/<name>.json` (this module: where and how it is placed). Data only; the placement code is `mc_core::structure::custom`.
//!
//! A structure is either a **village piece** (a house the village generator places along the roads, door towards the road, with a weight and a
//! random maximum per village like the vanilla pieces; optionally in the place of a vanilla piece) or **standalone** (placed on its own on a
//! grid of regions like temples, or by a chance per chunk, in chosen biomes, on the surface / at sea level / underground).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pack::{valid_item_name, ContentPack};

/// The `format` of the `.json` this code writes (a newer one is refused with a message).
pub const FORMAT: u32 = 1;
pub const MAX_JSON: usize = 64 << 10;
/// The largest village piece side (the village generator keeps to 112 blocks from the well).
pub const MAX_VILLAGE_SIDE: usize = 40;
pub const MAX_VILLAGE_HEIGHT: usize = 64;
pub const MAX_STANDALONE_SIDE: usize = 192;
pub const MAX_HEIGHT: usize = 250;

/// The vanilla village pieces a custom piece can take the place of: (key in the JSON, label).
pub const VANILLA_PIECES: [(&str, &str); 9] = [
    ("small_house", "Small house"),
    ("church", "Church"),
    ("library", "Library"),
    ("farmer_house", "Farmer's house"),
    ("butcher_shop", "Butcher's shop"),
    ("double_farm", "Large farm"),
    ("farm", "Small farm"),
    ("smithy", "Smithy"),
    ("large_house", "Large house"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A house of the village generator.
    #[default]
    Village,
    /// Placed on its own.
    Standalone,
}

/// A face of the schematic: where its front door is. MCEdit's north is the low z index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    North,
    East,
    South,
    West,
}

impl Side {
    /// Quarter turns clockwise that bring this face to the north.
    pub fn turns_to_north(self) -> u8 {
        match self {
            Side::North => 0,
            Side::West => 1,
            Side::South => 2,
            Side::East => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Side::North => "north (low z)",
            Side::East => "east (high x)",
            Side::South => "south (high z)",
            Side::West => "west (low x)",
        }
    }

    pub const ALL: [Side; 4] = [Side::North, Side::East, Side::South, Side::West];
}

/// What air in the schematic does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Air {
    /// Air blocks clear whatever is there (a house: its inside is empty).
    #[default]
    Clear,
    /// Air blocks leave the terrain alone (scenery with a ragged outline).
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum YMode {
    /// On the ground: the floor layer at the average surface height of its footprint.
    #[default]
    Surface,
    /// Floor layer on the sea level (63), the foundation reaches down to the sea floor.
    SeaLevel,
    /// Somewhere in `y_min ..= y_max`.
    Underground,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RarityMode {
    /// One per region of `spacing` chunks, at least `separation` chunks from the region's edge (as temples).
    #[default]
    Grid,
    /// Each chunk has `chance` of holding one.
    Chance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    #[default]
    Random,
    /// The schematic as it is, its front towards the north.
    Fixed,
}

/// Whether `id` can fill the columns under a structure: a block world generation can place (`mc_worldgen_config::is_generatable_block`; the ids
/// 160 to 169 are no block, and the world refuses to place them), and one that makes sense as a solid fill (no block entity, no two-block block, no
/// liquid, no piston part, no fire or portal).
pub fn valid_foundation_block(id: i32) -> bool {
    mc_worldgen_config::is_generatable_block(id)
        && !matches!(
            id,
            8..=11 | 23 | 25 | 26 | 29 | 33 | 34 | 36 | 51 | 52 | 54 | 61 | 62 | 63 | 64 | 68 | 71 | 84 | 90 | 116 | 117 | 119 | 120 | 130 | 137 | 138 | 144 | 146 | 149 | 150 | 151 | 154 | 158
        )
}

/// Terrain fit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fit {
    /// Fill the columns under the structure down to the ground.
    pub foundation: bool,
    /// The block id of the foundation (4 = cobblestone).
    pub foundation_block: i32,
    /// Remove what is above the structure (trees, hills) in its footprint.
    pub clear_above: bool,
    /// Layers of the schematic that go below the ground level (0 = the first layer is the floor).
    pub sink: i32,
}

impl Default for Fit {
    fn default() -> Self {
        Fit { foundation: true, foundation_block: 4, clear_above: true, sink: 0 }
    }
}

/// Village piece settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Village {
    /// The weight of the piece among the buildings (vanilla: small house 4, church 20, library 20, farmer 3, butcher 15, farms 3, smithy 15, large house 8).
    pub weight: i32,
    /// The most pieces of this kind in one village: a random number from `max_min` to `max_max` (vanilla draws like `nextInt(2 + size, 4 + size * 2)`).
    pub max_min: i32,
    pub max_max: i32,
    /// A vanilla piece (see [`VANILLA_PIECES`]) whose place (weight, maximum) this piece takes; empty = an additional piece.
    pub replaces: String,
    /// Villagers that live in it (0 to 8) and their profession (0 farmer, 1 librarian, 2 priest, 3 smith, 4 butcher).
    pub villagers: i32,
    pub profession: i32,
    /// In a desert village: logs and cobblestone become sandstone, planks smooth sandstone, stairs sandstone stairs.
    pub desert_swap: bool,
}

impl Default for Village {
    fn default() -> Self {
        Village { weight: 10, max_min: 1, max_max: 3, replaces: String::new(), villagers: 1, profession: 0, desert_swap: true }
    }
}

/// Standalone settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Standalone {
    pub rarity: RarityMode,
    /// Grid: the region size in chunks (vanilla temples 32), and the gap to the region edge (vanilla 8). `separation` < `spacing`.
    pub spacing: i32,
    pub separation: i32,
    /// Grid: the chance that a region has one at all (1 = every region). Chance mode: the chance per chunk.
    pub chance: f64,
    /// Biome ids it may start in; empty = every biome.
    pub biomes: Vec<i32>,
    pub y_mode: YMode,
    pub y_min: i32,
    pub y_max: i32,
    pub rotation: Rotation,
    /// Also mirror the schematic at random.
    pub mirror: bool,
}

impl Default for Standalone {
    fn default() -> Self {
        Standalone { rarity: RarityMode::Grid, spacing: 24, separation: 6, chance: 1.0, biomes: Vec::new(), y_mode: YMode::Surface, y_min: 8, y_max: 50, rotation: Rotation::Random, mirror: false }
    }
}

/// Deterministic decay (STRUCTURES-1): a structure placed as a ruin. Every number is a chance, 0 (the default: the schematic as it is) to 1. The
/// choices are hashes of the world seed and the block's place (SplitMix64), never a draw from a `Random`, so a structure placed chunk by chunk
/// decays the same way however the chunks come.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Decay {
    /// Stone bricks become mossy stone bricks, cobblestone mossy cobblestone, cobblestone walls mossy walls.
    pub mossy: f64,
    /// Stone bricks become cracked stone bricks.
    pub cracked: f64,
    /// A column of the schematic loses its top blocks (1 to `crumble_max` of them, the ruin blocks only: bricks, cobble, walls, slabs, stairs,
    /// fences, torches ...) with this chance.
    pub crumble: f64,
    pub crumble_max: i32,
    /// An air cell of the schematic next to a ruin block grows a vine on it with this chance (the cell must be air in the world too).
    pub vines: f64,
}

impl Decay {
    pub fn is_none(&self) -> bool {
        self.mossy <= 0.0 && self.cracked <= 0.0 && (self.crumble <= 0.0 || self.crumble_max <= 0) && self.vines <= 0.0
    }
}

/// `structures/<name>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StructureDef {
    pub format: u32,
    /// A name for lists (free text).
    pub title: String,
    pub kind: Kind,
    /// The face of the schematic with the front door (the village road meets it); north = the low z index.
    pub entrance: Side,
    pub air: Air,
    pub fit: Fit,
    pub village: Village,
    pub standalone: Standalone,
    /// Present: the chests of the schematic are placed empty and wait for this loot table (ST-6). Absent: they keep the items of the schematic.
    pub loot_table: String,
    /// STRUCTURES-1: a block id of the schematic that stands for "clear to air here" even with `air: keep` (a sunken courtyard dug into a
    /// hillside: the terrain stays around it, the pit is dug out). 0 = none.
    pub void_block: i32,
    /// STRUCTURES-1: deterministic decay (none by default).
    pub decay: Decay,
}

impl Default for StructureDef {
    fn default() -> Self {
        StructureDef {
            format: FORMAT,
            title: String::new(),
            kind: Kind::Village,
            entrance: Side::North,
            air: Air::Clear,
            fit: Fit::default(),
            village: Village::default(),
            standalone: Standalone::default(),
            loot_table: String::new(),
            void_block: 0,
            decay: Decay::default(),
        }
    }
}

impl StructureDef {
    pub fn parse(bytes: &[u8]) -> Result<StructureDef, String> {
        if bytes.len() > MAX_JSON {
            return Err(format!("the structure file is {} bytes (the limit is {MAX_JSON})", bytes.len()));
        }
        let def: StructureDef = serde_json::from_slice(bytes).map_err(|e| format!("not a structure file: {e}"))?;
        if def.format > FORMAT {
            return Err(format!("structure format {} was made by a newer version of the game (this one reads up to {FORMAT})", def.format));
        }
        def.validate(None)?;
        Ok(def)
    }

    /// Pretty JSON, keys in the declaration order.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a structure def serialises");
        s.push('\n');
        s
    }

    /// The first thing wrong, in words. `size` = (width, height, length) of the schematic, when known.
    pub fn validate(&self, size: Option<(usize, usize, usize)>) -> Result<(), String> {
        let bad = |m: String| Err(m);
        if self.title.chars().count() > 64 || self.title.chars().any(char::is_control) {
            return bad("the title is longer than 64 characters or has control characters".into());
        }
        if !valid_foundation_block(self.fit.foundation_block) {
            return bad(format!("foundation block {} is not a block a foundation can be made of (1 to 159 and 170 to 173 are the blocks of this game; no block with a block entity, no two-block or liquid or piston block)", self.fit.foundation_block));
        }
        if !(0..=64).contains(&self.fit.sink) {
            return bad("sink must be 0 to 64".into());
        }
        let v = &self.village;
        if !(1..=1000).contains(&v.weight) {
            return bad("the village weight must be 1 to 1000".into());
        }
        if v.max_min < 0 || v.max_max < v.max_min || v.max_max > 64 {
            return bad("the village maximum must be 0 to 64, the low end not above the high end".into());
        }
        if !v.replaces.is_empty() && !VANILLA_PIECES.iter().any(|p| p.0 == v.replaces) {
            return bad(format!("\"{}\" is not a vanilla village piece", v.replaces));
        }
        if !(0..=8).contains(&v.villagers) || !(0..=4).contains(&v.profession) {
            return bad("villagers must be 0 to 8 and the profession 0 to 4".into());
        }
        let s = &self.standalone;
        if !(2..=1000).contains(&s.spacing) || s.separation < 0 || s.separation >= s.spacing {
            return bad("spacing must be 2 to 1000 chunks and the separation 0 up to below the spacing".into());
        }
        if !(0.0..=1.0).contains(&s.chance) || s.chance.is_nan() {
            return bad("the chance must be between 0 and 1".into());
        }
        if s.y_min < 1 || s.y_max > 250 || s.y_max < s.y_min {
            return bad("the underground range must be inside 1 to 250".into());
        }
        if s.biomes.len() > 64 || s.biomes.iter().any(|b| !(0..=255).contains(b)) {
            return bad("the biome list holds at most 64 biome ids (0 to 255)".into());
        }
        if self.loot_table.len() > 128 || self.loot_table.chars().any(char::is_control) {
            return bad("the loot table name is too long".into());
        }
        if !(0..=255).contains(&self.void_block) {
            return bad("the void block must be a block id (0 = none)".into());
        }
        let d = &self.decay;
        for (name, v) in [("mossy", d.mossy), ("cracked", d.cracked), ("crumble", d.crumble), ("vines", d.vines)] {
            if !(0.0..=1.0).contains(&v) || v.is_nan() {
                return bad(format!("decay.{name} must be between 0 and 1"));
            }
        }
        if !(0..=16).contains(&d.crumble_max) {
            return bad("decay.crumble_max must be 0 to 16".into());
        }
        if let Some((w, h, l)) = size {
            let (max_side, max_h) = if self.kind == Kind::Village { (MAX_VILLAGE_SIDE, MAX_VILLAGE_HEIGHT) } else { (MAX_STANDALONE_SIDE, MAX_HEIGHT) };
            if w == 0 || h == 0 || l == 0 {
                return bad("the schematic is empty".into());
            }
            if w > max_side || l > max_side || h > max_h {
                return bad(format!(
                    "the schematic is {w} x {h} x {l} (width x height x length); a {} is at most {max_side} x {max_h} x {max_side}",
                    if self.kind == Kind::Village { "village piece" } else { "standalone structure" }
                ));
            }
            if self.fit.sink as usize >= h {
                return bad("sink must be less than the height of the schematic".into());
            }
        }
        Ok(())
    }

    /// The vanilla biome list the Studio offers: (id, name) of the 23 vanilla biomes.
    pub fn vanilla_biomes() -> &'static [(i32, &'static str)] {
        &[
            (0, "Ocean"),
            (1, "Plains"),
            (2, "Desert"),
            (3, "Extreme Hills"),
            (4, "Forest"),
            (5, "Taiga"),
            (6, "Swampland"),
            (7, "River"),
            (10, "Frozen Ocean"),
            (11, "Frozen River"),
            (12, "Ice Plains"),
            (13, "Ice Mountains"),
            (14, "Mushroom Island"),
            (15, "Mushroom Shore"),
            (16, "Beach"),
            (17, "Desert Hills"),
            (18, "Forest Hills"),
            (19, "Taiga Hills"),
            (20, "Extreme Hills Edge"),
            (21, "Jungle"),
            (22, "Jungle Hills"),
        ]
    }
}

/// One structure of a pack: its name (the file name without extension), the placement and the schematic file's bytes.
#[derive(Clone, Debug)]
pub struct StructureEntry {
    pub name: String,
    pub def: StructureDef,
    pub schematic: Vec<u8>,
}

/// The structures of a pack. An entry that does not parse is reported (the pack still loads; the rest is used).
pub fn read_pack(pack: &ContentPack) -> (Vec<StructureEntry>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (path, json) in &pack.entries {
        let Some(name) = path.strip_prefix("structures/").and_then(|r| r.strip_suffix(".json")) else { continue };
        let schem_path = format!("structures/{name}.schematic");
        let Some(schem) = pack.entries.get(&schem_path) else {
            problems.push(format!("{path}: there is no {schem_path} to place"));
            continue;
        };
        match StructureDef::parse(json) {
            Ok(def) => out.push(StructureEntry { name: name.to_string(), def, schematic: schem.clone() }),
            Err(e) => problems.push(format!("{path}: {e}")),
        }
    }
    (out, problems)
}

/// The structures of a world's active packs in order, each with its key `pack_id:name` (a later pack's structure of the same key comes later and
/// replaces the earlier one when they are built), and the problems found.
pub fn from_content(c: &crate::world::WorldContent) -> (Vec<(String, StructureEntry)>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for lp in c.active() {
        let (list, more) = read_pack(&lp.pack);
        problems.extend(more.into_iter().map(|m| format!("{}: {m}", lp.file)));
        for e in list {
            out.push((format!("{}:{}", lp.pack.manifest.id, e.name), e));
        }
    }
    (out, problems)
}

/// The pack entries of one structure (`structures/<name>.json` and `.schematic`), to hand to `ContentPack::build` as extra entries.
pub fn pack_entries(name: &str, def: &StructureDef, schematic: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if !valid_item_name(name) {
        return Err(format!("\"{name}\" is not a usable structure name (1 to 64 characters of a-z 0-9 _ -)"));
    }
    def.validate(None)?;
    if schematic.len() > 4 << 20 {
        return Err(format!("the schematic is {} bytes (the limit is 4 MiB)", schematic.len()));
    }
    let mut m = BTreeMap::new();
    m.insert(format!("structures/{name}.json"), def.to_json().into_bytes());
    m.insert(format!("structures/{name}.schematic"), schematic.to_vec());
    Ok(m)
}

/// `Tall House!` -> `tall_house` (a valid structure name; `structure` when nothing is left).
pub fn name_from(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out: String = out.trim_matches('_').chars().take(48).collect();
    if out.is_empty() {
        "structure".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::Meta;

    #[test]
    fn a_foundation_block_the_world_cannot_place_is_refused() {
        let with = |id: i32| {
            let mut d = StructureDef::default();
            d.fit.foundation_block = id;
            d.validate(None)
        };
        for ok in [1, 3, 4, 98, 159, 170, 173] {
            with(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        // 160..=169 are no blocks (placing one panicked the server in population); a chest, a bed, water, a piston extension make no foundation
        for bad in [0, -1, 160, 165, 169, 174, 255, 54, 26, 9, 36, 52] {
            assert!(with(bad).unwrap_err().contains("foundation block"), "{bad}");
        }
    }

    #[test]
    fn a_default_def_round_trips_and_is_valid() {
        let d = StructureDef::default();
        d.validate(Some((9, 7, 12))).unwrap();
        let back = StructureDef::parse(d.to_json().as_bytes()).unwrap();
        assert_eq!(d, back);
    }

    #[test]
    fn missing_keys_take_defaults_and_unknown_keys_are_ignored() {
        let d = StructureDef::parse(br#"{"kind":"standalone","standalone":{"spacing":40,"separation":10},"from_the_future":1}"#).unwrap();
        assert_eq!(d.kind, Kind::Standalone);
        assert_eq!((d.standalone.spacing, d.standalone.separation, d.standalone.chance), (40, 10, 1.0));
        assert_eq!(d.fit, Fit::default());
        assert!(StructureDef::parse(br#"{"format":99}"#).unwrap_err().contains("newer"));
    }

    #[test]
    fn bad_numbers_are_refused_in_words() {
        let mut d = StructureDef::default();
        d.village.max_min = 5;
        d.village.max_max = 2;
        assert!(d.validate(None).unwrap_err().contains("maximum"));
        let mut d = StructureDef::default();
        d.village.replaces = "castle".into();
        assert!(d.validate(None).unwrap_err().contains("not a vanilla village piece"));
        let mut d = StructureDef { kind: Kind::Standalone, ..StructureDef::default() };
        d.standalone.separation = d.standalone.spacing;
        assert!(d.validate(None).unwrap_err().contains("separation"));
        let d = StructureDef::default();
        assert!(d.validate(Some((60, 5, 5))).unwrap_err().contains("at most"));
    }

    #[test]
    fn a_pack_with_a_structure_reads_it_back() {
        let d = StructureDef { title: "Tall house".into(), ..StructureDef::default() };
        let extra = pack_entries("tall_house", &d, b"not really a schematic").unwrap();
        let pack = ContentPack::build(&Meta { name: "Villages Plus".into(), ..Meta::default() }, "test", None, extra).unwrap();
        assert_eq!(pack.summary().structures, 1);
        assert_eq!(pack.provides(), vec![("structure", "tall_house".to_string())]);
        let (list, problems) = read_pack(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!((list.len(), list[0].name.as_str(), list[0].def.title.as_str()), (1, "tall_house", "Tall house"));
        // a json without its schematic is reported, not fatal
        let mut only_json = BTreeMap::new();
        only_json.insert("structures/x.json".to_string(), d.to_json().into_bytes());
        let pack = ContentPack::build(&Meta { name: "P".into(), ..Meta::default() }, "test", None, only_json).unwrap();
        let (list, problems) = read_pack(&pack);
        assert!(list.is_empty() && problems[0].contains("no structures/x.schematic"), "{problems:?}");
    }

    #[test]
    fn names_are_made_from_text() {
        assert_eq!(name_from("Tall House!"), "tall_house");
        assert_eq!(name_from("???"), "structure");
        assert!(valid_item_name(&name_from("Ünï 12")));
    }
}
