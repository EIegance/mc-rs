//! Best-item ranking (design 4): the tool table, the tiers, food, worn tools and the "best" key.
//!
//! Everything is integer maths so that the order is exact and the same on every machine: sword damage in quarter
//! points (1.25 per Sharpness level is 5 quarters), saturation in tenths. A key is a `Vec<i64>` compared
//! lexicographically, higher is better; keys are only compared between stacks of one tool type under one rule.
//! The numbers are `Item.Tier` (reference `Item.java`), `ToolItem`, `SwordItem` and the `FoodItem` constructors;
//! `tests/inv_sort_rules.rs` checks the tier durabilities against `item_table.rs`.

use super::groups_table::GROUPS;
use super::key::lookup;
use crate::item::{by_id, ItemStack};
use crate::nbt::Nbt;

/// `Item.Tier` (the part that matters for ranking). Declared in the design's table order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tier {
    Wood,
    Stone,
    Iron,
    Gold,
    Diamond,
}

impl Tier {
    /// `getLevel()`: wood 0, stone 1, iron 2, diamond 3, gold 0.
    pub fn harvest_level(self) -> i64 {
        match self {
            Tier::Wood | Tier::Gold => 0,
            Tier::Stone => 1,
            Tier::Iron => 2,
            Tier::Diamond => 3,
        }
    }

    /// `getDurability()`.
    pub fn durability(self) -> i32 {
        match self {
            Tier::Wood => 59,
            Tier::Stone => 131,
            Tier::Iron => 250,
            Tier::Diamond => 1561,
            Tier::Gold => 32,
        }
    }

    /// `getMiningSpeed()` (whole numbers in 1.6.4).
    pub fn mining_speed(self) -> i64 {
        match self {
            Tier::Wood => 2,
            Tier::Stone => 4,
            Tier::Iron => 6,
            Tier::Diamond => 8,
            Tier::Gold => 12,
        }
    }

    /// `getAttackDamage()` (the part a tier adds to a sword's 4).
    pub fn attack_damage(self) -> i64 {
        match self {
            Tier::Wood | Tier::Gold => 0,
            Tier::Stone => 1,
            Tier::Iron => 2,
            Tier::Diamond => 3,
        }
    }
}

/// The tool types of design 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ToolType {
    Sword,
    Pickaxe,
    Axe,
    Shovel,
    Hoe,
    Bow,
    FishingRod,
    Shears,
    FlintAndSteel,
    CarrotOnAStick,
}

impl ToolType {
    pub const ALL: [ToolType; 10] = [
        ToolType::Sword,
        ToolType::Pickaxe,
        ToolType::Axe,
        ToolType::Shovel,
        ToolType::Hoe,
        ToolType::Bow,
        ToolType::FishingRod,
        ToolType::Shears,
        ToolType::FlintAndSteel,
        ToolType::CarrotOnAStick,
    ];

    /// The word of the layouts file.
    pub fn word(self) -> &'static str {
        match self {
            ToolType::Sword => "sword",
            ToolType::Pickaxe => "pickaxe",
            ToolType::Axe => "axe",
            ToolType::Shovel => "shovel",
            ToolType::Hoe => "hoe",
            ToolType::Bow => "bow",
            ToolType::FishingRod => "fishing_rod",
            ToolType::Shears => "shears",
            ToolType::FlintAndSteel => "flint_and_steel",
            ToolType::CarrotOnAStick => "carrot_on_a_stick",
        }
    }

    pub fn from_word(w: &str) -> Option<ToolType> {
        ToolType::ALL.into_iter().find(|t| t.word() == w)
    }

    /// Pickaxe, axe and shovel: the types Silk Touch, Fortune and Efficiency preferences apply to.
    pub fn is_digger(self) -> bool {
        matches!(self, ToolType::Pickaxe | ToolType::Axe | ToolType::Shovel)
    }

    /// The item ids of the type, tiered types in the order wood, stone, iron, gold, diamond.
    pub fn ids(self) -> &'static [i32] {
        match self {
            ToolType::Sword => &[268, 272, 267, 283, 276],
            ToolType::Pickaxe => &[270, 274, 257, 285, 278],
            ToolType::Axe => &[271, 275, 258, 286, 279],
            ToolType::Shovel => &[269, 273, 256, 284, 277],
            ToolType::Hoe => &[290, 291, 292, 294, 293],
            ToolType::Bow => &[261],
            ToolType::FishingRod => &[346],
            ToolType::Shears => &[359],
            ToolType::FlintAndSteel => &[259],
            ToolType::CarrotOnAStick => &[398],
        }
    }
}

const TIER_ORDER: [Tier; 5] = [Tier::Wood, Tier::Stone, Tier::Iron, Tier::Gold, Tier::Diamond];

/// The tool type of an item id and its tier (`None` for the untiered types).
pub fn tool_of(id: i32) -> Option<(ToolType, Option<Tier>)> {
    for t in ToolType::ALL {
        if let Some(i) = t.ids().iter().position(|&x| x == id) {
            return Some((t, (t.ids().len() == 5).then(|| TIER_ORDER[i])));
        }
    }
    None
}

/// Enchantment ids of 1.6.4.
pub mod ench {
    pub const SHARPNESS: i32 = 16;
    pub const SMITE: i32 = 17;
    pub const BANE_OF_ARTHROPODS: i32 = 18;
    pub const KNOCKBACK: i32 = 19;
    pub const FIRE_ASPECT: i32 = 20;
    pub const LOOTING: i32 = 21;
    pub const EFFICIENCY: i32 = 32;
    pub const SILK_TOUCH: i32 = 33;
    pub const UNBREAKING: i32 = 34;
    pub const FORTUNE: i32 = 35;
    pub const POWER: i32 = 48;
    pub const PUNCH: i32 = 49;
    pub const FLAME: i32 = 50;
    pub const INFINITY: i32 = 51;
}

/// The level of enchantment `id` in the stack's `ench` list (the highest if it is listed twice), 0 when absent.
pub fn ench_level(stack: &ItemStack, id: i32) -> i32 {
    let Some(Nbt::List(l)) = stack.nbt.as_ref().and_then(|t| t.get("ench")) else {
        return 0;
    };
    let mut best = 0;
    for e in &l.elements {
        if let Nbt::Compound(c) = e {
            if let (Some(Nbt::Short(i)), Some(Nbt::Short(lvl))) = (c.get("id"), c.get("lvl")) {
                if i32::from(*i) == id {
                    best = best.max(i32::from(*lvl));
                }
            }
        }
    }
    best
}

/// The sum of all levels of the `ench` list.
fn ench_total(stack: &ItemStack) -> i64 {
    let Some(Nbt::List(l)) = stack.nbt.as_ref().and_then(|t| t.get("ench")) else {
        return 0;
    };
    l.elements
        .iter()
        .map(|e| match e {
            Nbt::Compound(c) => match c.get("lvl") {
                Some(Nbt::Short(v)) => i64::from(*v).max(0),
                _ => 0,
            },
            _ => 0,
        })
        .sum()
}

/// "Pick" of a tool rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Best,
    /// Reverses only the "effective uses left" key and moves it first after "usable".
    MostWorn,
}

/// "Prefer" of a tool rule (design 4): one enchantment that applies to the type, or `NoSilkTouch` for diggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prefer {
    Any,
    SilkTouch,
    Fortune,
    Efficiency,
    NoSilkTouch,
    Looting,
    FireAspect,
    Smite,
    BaneOfArthropods,
    Knockback,
    Infinity,
    Flame,
    Punch,
}

impl Prefer {
    pub const ALL: [Prefer; 13] = [
        Prefer::Any,
        Prefer::SilkTouch,
        Prefer::Fortune,
        Prefer::Efficiency,
        Prefer::NoSilkTouch,
        Prefer::Looting,
        Prefer::FireAspect,
        Prefer::Smite,
        Prefer::BaneOfArthropods,
        Prefer::Knockback,
        Prefer::Infinity,
        Prefer::Flame,
        Prefer::Punch,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Prefer::Any => "any",
            Prefer::SilkTouch => "silk_touch",
            Prefer::Fortune => "fortune",
            Prefer::Efficiency => "efficiency",
            Prefer::NoSilkTouch => "no_silk_touch",
            Prefer::Looting => "looting",
            Prefer::FireAspect => "fire_aspect",
            Prefer::Smite => "smite",
            Prefer::BaneOfArthropods => "bane_of_arthropods",
            Prefer::Knockback => "knockback",
            Prefer::Infinity => "infinity",
            Prefer::Flame => "flame",
            Prefer::Punch => "punch",
        }
    }

    pub fn from_word(w: &str) -> Option<Prefer> {
        Prefer::ALL.into_iter().find(|p| p.word() == w)
    }

    /// Whether the editor may offer this preference for the tool type.
    pub fn applies_to(self, tool: ToolType) -> bool {
        match self {
            Prefer::Any => true,
            Prefer::SilkTouch | Prefer::Fortune | Prefer::Efficiency | Prefer::NoSilkTouch => tool.is_digger(),
            Prefer::Looting | Prefer::FireAspect | Prefer::Smite | Prefer::BaneOfArthropods | Prefer::Knockback => {
                tool == ToolType::Sword
            }
            Prefer::Infinity | Prefer::Flame | Prefer::Punch => tool == ToolType::Bow,
        }
    }

    fn enchantment(self) -> Option<i32> {
        Some(match self {
            Prefer::SilkTouch | Prefer::NoSilkTouch => ench::SILK_TOUCH,
            Prefer::Fortune => ench::FORTUNE,
            Prefer::Efficiency => ench::EFFICIENCY,
            Prefer::Looting => ench::LOOTING,
            Prefer::FireAspect => ench::FIRE_ASPECT,
            Prefer::Smite => ench::SMITE,
            Prefer::BaneOfArthropods => ench::BANE_OF_ARTHROPODS,
            Prefer::Knockback => ench::KNOCKBACK,
            Prefer::Infinity => ench::INFINITY,
            Prefer::Flame => ench::FLAME,
            Prefer::Punch => ench::PUNCH,
            Prefer::Any => return None,
        })
    }

    /// 1 when the stack has what the preference asks for.
    fn matches(self, stack: &ItemStack) -> i64 {
        match self {
            Prefer::Any => 0,
            Prefer::NoSilkTouch => i64::from(ench_level(stack, ench::SILK_TOUCH) == 0),
            p => i64::from(ench_level(stack, p.enchantment().unwrap_or(0)) > 0),
        }
    }
}

/// The settings that change the ranking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankOptions {
    /// "Save Worn Tools" (default on).
    pub save_worn: bool,
    /// A tool is worn under this percent of `maxDamage` (default 5) ...
    pub worn_percent: i64,
    /// ... or under this many uses left (default 2).
    pub worn_min_uses: i64,
}

impl Default for RankOptions {
    fn default() -> Self {
        RankOptions { save_worn: true, worn_percent: 5, worn_min_uses: 2 }
    }
}

/// The uses a damageable stack has left: `maxDamage - damage + 1` (it breaks when the damage passes `maxDamage`).
pub fn uses_left(stack: &ItemStack) -> i64 {
    i64::from(stack.max_damage()) - i64::from(stack.metadata) + 1
}

/// `uses_left x (Unbreaking + 1)`: the expected value of vanilla's `1/(level+1)` chance to take damage.
pub fn effective_uses(stack: &ItemStack) -> i64 {
    uses_left(stack).max(0) * (i64::from(ench_level(stack, ench::UNBREAKING)) + 1)
}

/// Worn: "Save Worn Tools" is on and the uses left are under `worn_percent` of `maxDamage` or under `worn_min_uses`.
/// Undamageable stacks are never worn.
pub fn is_worn(stack: &ItemStack, o: &RankOptions) -> bool {
    let max = i64::from(stack.max_damage());
    if !o.save_worn || max <= 0 {
        return false;
    }
    let left = uses_left(stack);
    left < o.worn_min_uses || left * 100 < o.worn_percent * max
}

/// The "best" key of a tool stack (design 4), higher is better. `stack` must be of `tool`'s type.
/// Order: usable; (Most Worn: fewest effective uses); prefer match; the type's own keys; (Best: most effective uses).
/// Two keys of one tool type and one rule always have the same length.
pub fn best_key(tool: ToolType, stack: &ItemStack, pick: Pick, prefer: Prefer, o: &RankOptions) -> Vec<i64> {
    let lvl = |id| i64::from(ench_level(stack, id));
    let uses = effective_uses(stack);
    let tier = tool_of(stack.id).and_then(|t| t.1);
    let mut k = vec![i64::from(!is_worn(stack, o))];
    if pick == Pick::MostWorn {
        k.push(-uses);
    }
    k.push(prefer.matches(stack));
    let speed = |t: Option<Tier>| t.map_or(0, Tier::mining_speed) + if lvl(ench::EFFICIENCY) > 0 { lvl(ench::EFFICIENCY).pow(2) + 1 } else { 0 };
    match tool {
        ToolType::Sword => {
            let atk = 4 + tier.map_or(0, Tier::attack_damage);
            k.push(atk * 4 + 5 * lvl(ench::SHARPNESS));
            k.push(lvl(ench::FIRE_ASPECT) + lvl(ench::KNOCKBACK) + lvl(ench::LOOTING));
        }
        ToolType::Pickaxe => {
            k.push(tier.map_or(0, Tier::harvest_level));
            k.push(speed(tier));
            k.push(lvl(ench::FORTUNE));
            k.push(lvl(ench::UNBREAKING));
        }
        ToolType::Axe | ToolType::Shovel => {
            k.push(speed(tier));
            k.push(lvl(ench::UNBREAKING));
        }
        ToolType::Hoe => {}
        ToolType::Bow => {
            k.push(lvl(ench::POWER));
            k.push(lvl(ench::FLAME) + lvl(ench::PUNCH) + lvl(ench::INFINITY));
        }
        ToolType::FishingRod | ToolType::Shears | ToolType::FlintAndSteel | ToolType::CarrotOnAStick => {
            k.push(lvl(ench::UNBREAKING));
        }
    }
    if pick == Pick::Best {
        k.push(uses);
    }
    k
}

/// `u32` rank for the sort key (design 3.3 `quality_rank`, smaller sorts first): 0 for anything that is not a tool,
/// for a tool `u32::MAX` minus its total enchantment levels, so that of two tools of one id and damage the more
/// enchanted one sorts first. Tier and damage are already in the earlier key fields (the id, the metadata).
pub fn quality_rank(stack: &ItemStack) -> u32 {
    match tool_of(stack.id) {
        Some(_) => u32::MAX - ench_total(stack).clamp(0, 1_000_000) as u32,
        None => 0,
    }
}

/// What a food item gives (the `FoodItem` constructor numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodInfo {
    pub hunger: i64,
    /// Saturation in tenths (0.6F is 6).
    pub saturation_tenths: i64,
    /// Rotten flesh, spider eye, poisonous potato, raw chicken (hunger / poison) and the golden apple and golden
    /// carrot (kept for emergencies and brewing): ranked last among food.
    pub avoided: bool,
}

/// `(id, hunger points, saturation tenths)` of every item that is eaten. Cake (an item that places a block) and the
/// milk bucket are not `FoodItem`s.
pub const FOODS: [(i32, i64, i64); 22] = [
    (260, 4, 3),
    (297, 5, 6),
    (319, 3, 3),
    (320, 8, 8),
    (322, 4, 12),
    (349, 2, 3),
    (350, 5, 6),
    (357, 2, 1),
    (360, 2, 3),
    (363, 3, 3),
    (364, 8, 8),
    (365, 2, 3),
    (366, 6, 6),
    (367, 4, 1),
    (375, 2, 8),
    (391, 4, 6),
    (392, 1, 3),
    (393, 6, 6),
    (394, 2, 3),
    (396, 6, 12),
    (400, 8, 3),
    (282, 6, 6),
];

const AVOIDED: [i32; 6] = [367, 375, 394, 365, 322, 396];

pub fn food_of(id: i32) -> Option<FoodInfo> {
    FOODS.iter().find(|f| f.0 == id).map(|f| FoodInfo { hunger: f.1, saturation_tenths: f.2, avoided: AVOIDED.contains(&f.0) })
}

/// The "best" key of food: not avoided, hunger points, saturation.
pub fn food_key(stack: &ItemStack) -> Vec<i64> {
    match food_of(stack.id) {
        Some(f) => vec![i64::from(!f.avoided), f.hunger, f.saturation_tenths],
        None => vec![0, 0, 0],
    }
}

/// The "Building Block" candidates: block items (ids below 256) of the building groups (natural, stone, wood, crafted,
/// colourful blocks; the first five groups of the table).
pub fn is_building_block(id: i32, meta: i32) -> bool {
    debug_assert!(GROUPS.len() > 4);
    id < 256 && by_id(id).is_some() && lookup(id, meta).is_some_and(|e| e.group <= 4)
}
