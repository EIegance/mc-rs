//! The `loot` section of a pack (ST-6): loot tables in the style of modern Minecraft - pools with rolls, weighted entries, conditions and
//! functions - for the items and blocks of 1.6.4. Data only: the roll itself (the Random draws) is `mc_core::loot`.
//!
//! `loot/<name>.json` is one table, called `pack_id:name` in the world. A table can also **replace a vanilla table** (a chest kind, a mob's
//! drops, fishing) by listing its id in `"replaces"`; the vanilla ids are [`VANILLA`]. Unknown keys are ignored (tables written for newer
//! games load), an unknown function, condition or entry type is an error that says what is known.
//!
//! ```json
//! { "type": "minecraft:chest",
//!   "replaces": ["minecraft:chests/simple_dungeon"],
//!   "pools": [ {
//!     "rolls": { "min": 2, "max": 4 },
//!     "entries": [
//!       { "type": "minecraft:item", "name": "minecraft:iron_ingot", "weight": 10,
//!         "functions": [ { "function": "minecraft:set_count", "count": { "min": 1, "max": 5 } } ] },
//!       { "type": "minecraft:empty", "weight": 5 } ] } ] }
//! ```
//!
//! How 1.6.4 differs from modern Minecraft, and so how a few fields work:
//! * A `uniform` number always draws (`min + nextInt(max - min + 1)`), also when `min == max`; a plain number or `constant` never draws.
//! * A pool with a single usable entry does not draw to choose it (as modern Minecraft); `"draw_single": true` makes it draw anyway, as the
//!   1.6.4 weighted pick does (the jungle temple's dispensers).
//! * `"once": true` on an entry's function runs it once when the table starts (before any roll) and every pick of that entry gives that
//!   result: how 1.6.4's enchanted book entry works.
//! * Pool `functions` run before the entry is picked and apply to the picked stack (1.6.4's witch draws a count first). Only `set_count` is allowed
//!   there.
//! * `"drop_singly": true` (mob tables): each item of a stack is dropped on its own, as 1.6.4 mobs do.
//! * Mob tables carry what 1.6.4 does besides `dropFewItems`, in pools with a `"stage"`: `"drops"` (the default: the main drops), `"extras"`
//!   (after a variant's drops: the equipment pseudo-entry `minecraft:equipment` and the rare drop, a pool with the `rare_drop` condition) and
//!   `"final"` (after the death status: the creeper's music disc, `killed_by_skeleton`). `"experience"` is the mob's experience.
//! * A chest table fills a chest the 1.6.4 way: each stack goes to a random slot and replaces what is there.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::item_names;
use crate::pack::{valid_item_name, ContentPack};

pub const MAX_JSON: usize = 256 << 10;
pub const MAX_POOLS: usize = 32;
pub const MAX_ENTRIES: usize = 256;
pub const MAX_FUNCTIONS: usize = 16;
pub const MAX_CONDITIONS: usize = 8;
pub const MAX_NESTING: usize = 4;
pub const MAX_ROLLS: f64 = 1000.0;
pub const MAX_WEIGHT: i32 = 1_000_000;
/// The mob states a `mob_state` condition and `set_data` can read.
pub const STATES: [(&str, &str); 6] = [
    ("slime_size", "Slime size (1 small, 2 medium, 4 big)"),
    ("magma_cube_size", "Magma cube size (1, 2, 4)"),
    ("horse_type", "Horse type (0 horse, 1 donkey, 2 mule, 3 zombie, 4 skeleton)"),
    ("pig_saddled", "Pig saddled (1 yes, 0 no)"),
    ("sheep_sheared", "Sheep sheared (1 yes, 0 no)"),
    ("fleece_color", "Sheep wool colour (0 to 15)"),
];

/// What a vanilla table is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A chest of 27 slots (the stacks go to random slots).
    Chest,
    /// A dispenser of 9 slots.
    Dispenser,
    /// A mob's drops (`drop_singly`, rolled with the mob's Random).
    Entity,
    Fishing,
}

impl Kind {
    pub fn slots(self) -> i32 {
        match self {
            Kind::Chest => 27,
            Kind::Dispenser => 9,
            _ => 0,
        }
    }

    /// The `"type"` of a table of this kind.
    pub fn type_name(self) -> &'static str {
        match self {
            Kind::Chest | Kind::Dispenser => "minecraft:chest",
            Kind::Entity => "minecraft:entity",
            Kind::Fishing => "minecraft:fishing",
        }
    }
}

/// The vanilla tables: (id, label, kind).
pub const VANILLA: [(&str, &str, Kind); 37] = [
    ("minecraft:chests/simple_dungeon", "Dungeon chest", Kind::Chest),
    ("minecraft:chests/desert_pyramid", "Desert temple chest", Kind::Chest),
    ("minecraft:chests/jungle_temple", "Jungle temple chest", Kind::Chest),
    ("minecraft:chests/jungle_temple_dispenser", "Jungle temple dispenser", Kind::Dispenser),
    ("minecraft:chests/stronghold_corridor", "Stronghold corridor chest", Kind::Chest),
    ("minecraft:chests/stronghold_crossing", "Stronghold crossing chest", Kind::Chest),
    ("minecraft:chests/stronghold_library", "Stronghold library chest", Kind::Chest),
    ("minecraft:chests/abandoned_mineshaft", "Mineshaft chest minecart", Kind::Chest),
    ("minecraft:chests/village_blacksmith", "Village blacksmith chest", Kind::Chest),
    ("minecraft:chests/spawn_bonus_chest", "Bonus chest", Kind::Chest),
    ("minecraft:chests/nether_bridge", "Nether fortress chest", Kind::Chest),
    ("minecraft:gameplay/fishing", "Fishing", Kind::Fishing),
    ("minecraft:gameplay/fishing_modern", "Modern fishing (bp_fishing): fish, junk or treasure", Kind::Fishing),
    ("minecraft:gameplay/fishing/fish", "Modern fishing: the fish", Kind::Fishing),
    ("minecraft:gameplay/fishing/junk", "Modern fishing: the junk", Kind::Fishing),
    ("minecraft:gameplay/fishing/treasure", "Modern fishing: the treasure", Kind::Fishing),
    ("minecraft:entities/zombie", "Zombie drops", Kind::Entity),
    ("minecraft:entities/zombie_pigman", "Zombie pigman drops", Kind::Entity),
    ("minecraft:entities/skeleton", "Skeleton drops", Kind::Entity),
    ("minecraft:entities/wither_skeleton", "Wither skeleton drops", Kind::Entity),
    ("minecraft:entities/creeper", "Creeper drops", Kind::Entity),
    ("minecraft:entities/spider", "Spider and cave spider drops", Kind::Entity),
    ("minecraft:entities/slime", "Slime drops", Kind::Entity),
    ("minecraft:entities/magma_cube", "Magma cube drops", Kind::Entity),
    ("minecraft:entities/ghast", "Ghast drops", Kind::Entity),
    ("minecraft:entities/blaze", "Blaze drops", Kind::Entity),
    ("minecraft:entities/enderman", "Enderman drops", Kind::Entity),
    ("minecraft:entities/witch", "Witch drops", Kind::Entity),
    ("minecraft:entities/chicken", "Chicken drops", Kind::Entity),
    ("minecraft:entities/pig", "Pig drops", Kind::Entity),
    ("minecraft:entities/cow", "Cow and mooshroom drops", Kind::Entity),
    ("minecraft:entities/sheep", "Sheep drops", Kind::Entity),
    ("minecraft:entities/squid", "Squid drops", Kind::Entity),
    ("minecraft:entities/horse", "Horse, donkey, mule drops", Kind::Entity),
    ("minecraft:entities/iron_golem", "Iron golem drops", Kind::Entity),
    ("minecraft:entities/snow_golem", "Snow golem drops", Kind::Entity),
    ("minecraft:entities/wither", "Wither drops", Kind::Entity),
];

pub fn vanilla_kind(id: &str) -> Option<Kind> {
    VANILLA.iter().find(|v| v.0 == id).map(|v| v.2)
}

/// `chests/simple_dungeon` -> `minecraft:chests/simple_dungeon`.
pub fn full_id(id: &str) -> String {
    if id.contains(':') {
        id.to_string()
    } else {
        format!("minecraft:{id}")
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ model

/// A number: constant or uniform between two (both ends included).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Const(f64),
    Uniform(f64, f64),
}

impl Num {
    pub fn lo(self) -> f64 {
        match self {
            Num::Const(v) | Num::Uniform(v, _) => v,
        }
    }

    pub fn hi(self) -> f64 {
        match self {
            Num::Const(v) | Num::Uniform(_, v) => v,
        }
    }

    fn parse(v: &Value, what: &str) -> Result<Num, String> {
        match v {
            Value::Number(n) => Ok(Num::Const(n.as_f64().ok_or_else(|| format!("{what}: not a usable number"))?)),
            Value::Object(o) => {
                let num = |k: &str| o.get(k).and_then(Value::as_f64).ok_or_else(|| format!("{what}: \"{k}\" must be a number"));
                let ty = o.get("type").and_then(Value::as_str).map(|t| t.strip_prefix("minecraft:").unwrap_or(t));
                match ty {
                    Some("constant") => Ok(Num::Const(num("value")?)),
                    Some("uniform") => Ok(Num::Uniform(num("min")?, num("max")?)),
                    Some(other) => Err(format!("{what}: the number type \"{other}\" is not known (constant, uniform)")),
                    None if o.contains_key("value") => Ok(Num::Const(num("value")?)),
                    None => Ok(Num::Uniform(num("min")?, num("max")?)),
                }
            }
            _ => Err(format!("{what}: must be a number or {{\"min\": .., \"max\": ..}}")),
        }
    }

    pub fn to_json(self) -> Value {
        fn n(v: f64) -> Value {
            if v.fract() == 0.0 && v.abs() < 1e9 {
                json!(v as i64)
            } else {
                json!(v)
            }
        }
        match self {
            Num::Const(v) => n(v),
            Num::Uniform(a, b) => json!({"type": "minecraft:uniform", "min": n(a), "max": n(b)}),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    pub const ALL: [Cmp; 6] = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge];

    pub fn key(self) -> &'static str {
        match self {
            Cmp::Eq => "eq",
            Cmp::Ne => "ne",
            Cmp::Lt => "lt",
            Cmp::Le => "le",
            Cmp::Gt => "gt",
            Cmp::Ge => "ge",
        }
    }

    pub fn test(self, a: i32, b: i32) -> bool {
        match self {
            Cmp::Eq => a == b,
            Cmp::Ne => a != b,
            Cmp::Lt => a < b,
            Cmp::Le => a <= b,
            Cmp::Gt => a > b,
            Cmp::Ge => a >= b,
        }
    }

    fn from_key(s: &str) -> Option<Cmp> {
        Cmp::ALL.into_iter().find(|c| c.key() == s)
    }
}

/// When in a mob's death a pool is rolled (the places 1.6.4 draws in): see the module text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// `dropFewItems`: the main drops.
    #[default]
    Drops,
    /// `dropEquipment` and the rare drop: after the main drops (and a variant's drops).
    Extras,
    /// After the death status (and a horse's inventory): the creeper's music disc.
    Final,
}

impl Stage {
    pub const ALL: [Stage; 3] = [Stage::Drops, Stage::Extras, Stage::Final];

    pub fn key(self) -> &'static str {
        match self {
            Stage::Drops => "drops",
            Stage::Extras => "extras",
            Stage::Final => "final",
        }
    }

    fn from_key(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|k| k.key() == s)
    }
}

/// A mob's experience (`getExperiencePoints`): `amount` (a number drawn from the world's Random, or the value of the mob state `state`: a slime's
/// size), and with `equipment_bonus` 1 to 3 more (the mob's Random) for each piece of equipment that is not a sure drop.
#[derive(Clone, Debug, PartialEq)]
pub struct Experience {
    pub amount: Num,
    pub state: String,
    pub equipment_bonus: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// `nextFloat() < chance`.
    RandomChance(f64),
    /// `nextFloat() < chance + looting * per_level`.
    RandomChanceLooting { chance: f64, per_level: f64 },
    KilledByPlayer,
    /// The mob is burning (true) / not burning (false).
    OnFire(bool),
    /// A fishing hook floats in open water (modern `fishing_hook` `in_open_water`): the treasure of a catch needs it.
    OpenWater(bool),
    /// A mob state ([`STATES`]) between min and max (both included).
    State { state: String, min: i32, max: i32 },
    /// 1.6.4's `nextInt(bound + looting * looting_bound) <test> value`.
    RandomInt { bound: i32, looting_bound: i32, test: Cmp, value: i32 },
    /// 1.6.4's rare drop gate: `nextInt(bound) - looting < threshold` (the zombie's iron: `nextInt(200) - looting < 5`).
    RareDrop { bound: i32, threshold: i32 },
    /// The mob was killed by a skeleton (the creeper's music disc).
    KilledBySkeleton,
    /// The first term that holds ends it (later terms draw nothing).
    AnyOf(Vec<Cond>),
    AllOf(Vec<Cond>),
    Inverted(Box<Cond>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FuncKind {
    /// Sets the count (or adds to it); `max_per_looting` widens the top of a uniform count by that much per Looting level, in the same draw.
    SetCount { count: Num, add: bool, max_per_looting: i32 },
    /// Sets the metadata: a number, or a mob state when `state` is not empty.
    SetData { data: Num, state: String },
    /// Damage as the fraction of durability that is left... (modern: 1.0 is undamaged).
    SetDamage { damage: Num },
    /// A random enchantment (a book gets a stored one). `enchantments`: names or ids to choose from; empty = all of 1.6.4.
    EnchantRandomly { enchantments: Vec<String> },
    /// As an enchanting table with this many levels.
    EnchantWithLevels { levels: Num },
    /// With `count`: adds `count` times the Looting level (modern). Without: adds `nextInt(looting + 1)` (1.6.4), which draws only when the
    /// level is above 0, or always with `always_draw`.
    LootingEnchant { count: Option<Num>, always_draw: bool, limit: i32 },
    /// Replaces the item by what a furnace makes of it (when it makes something).
    FurnaceSmelt,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    pub kind: FuncKind,
    pub conditions: Vec<Cond>,
    /// Run once when the table starts instead of at each pick.
    pub once: bool,
}

impl Func {
    pub fn new(kind: FuncKind) -> Func {
        Func { kind, conditions: Vec::new(), once: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryKind {
    /// An item: its snake_case name ([`item_names`]) and the id and metadata it stands for.
    Item { name: String, id: i32, meta: i32 },
    Empty,
    /// Another table, rolled in place of this entry.
    Table(String),
    /// A mob's equipment (`dropEquipment`): each piece that is held drops with the chance the mob has for its slot, `nextFloat() - 0.01 * Looting <
    /// chance` for a player kill (a chance above 1 is a sure drop), a tool or armor worn down first. Needs a single-entry pool.
    Equipment,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: EntryKind,
    pub weight: i32,
    pub quality: i32,
    pub conditions: Vec<Cond>,
    pub functions: Vec<Func>,
}

impl Entry {
    pub fn item(name: &str, weight: i32) -> Entry {
        let (id, meta) = item_names::by_name(name).unwrap_or((1, 0));
        Entry { kind: EntryKind::Item { name: name.strip_prefix("minecraft:").unwrap_or(name).to_string(), id, meta }, weight, quality: 0, conditions: Vec::new(), functions: Vec::new() }
    }

    /// An item by id and metadata: its own name when it has one, else the name of metadata 0 and a `set_data` function.
    pub fn item_id(id: i32, meta: i32, weight: i32) -> Entry {
        match item_names::name_of(id, meta) {
            Some(n) => Entry { kind: EntryKind::Item { name: n.to_string(), id, meta }, weight, quality: 0, conditions: Vec::new(), functions: Vec::new() },
            None => {
                let name = item_names::name_of(id, 0).map_or_else(|| format!("item_{id}"), str::to_string);
                let mut e = Entry { kind: EntryKind::Item { name, id, meta: 0 }, weight, quality: 0, conditions: Vec::new(), functions: Vec::new() };
                if meta != 0 {
                    e.functions.push(Func::new(FuncKind::SetData { data: Num::Const(meta as f64), state: String::new() }));
                }
                e
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pool {
    pub rolls: Num,
    pub draw_single: bool,
    pub conditions: Vec<Cond>,
    /// Run before each pick (only `set_count`).
    pub functions: Vec<Func>,
    pub entries: Vec<Entry>,
    /// Mob tables: when in the death the pool is rolled.
    pub stage: Stage,
}

impl Default for Pool {
    fn default() -> Self {
        Pool { rolls: Num::Const(1.0), draw_single: false, conditions: Vec::new(), functions: Vec::new(), entries: Vec::new(), stage: Stage::Drops }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootTable {
    /// `minecraft:chest`, `minecraft:entity`, `minecraft:fishing` or `minecraft:generic` (informational; the place that rolls the table decides).
    pub kind: String,
    /// The vanilla table ids this table replaces.
    pub replaces: Vec<String>,
    pub drop_singly: bool,
    pub pools: Vec<Pool>,
    /// Mob tables: the experience. `None` leaves the mob's own 1.6.4 value.
    pub experience: Option<Experience>,
}

impl Default for LootTable {
    fn default() -> Self {
        LootTable { kind: "minecraft:generic".into(), replaces: Vec::new(), drop_singly: false, pools: Vec::new(), experience: None }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ parse

fn short(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

fn obj<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{what} must be a JSON object"))
}

fn int(o: &Map<String, Value>, k: &str, default: i32, what: &str) -> Result<i32, String> {
    match o.get(k) {
        None => Ok(default),
        Some(v) => v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| format!("{what}: \"{k}\" must be a whole number")),
    }
}

fn flag(o: &Map<String, Value>, k: &str, what: &str) -> Result<bool, String> {
    match o.get(k) {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| format!("{what}: \"{k}\" must be true or false")),
    }
}

fn float(o: &Map<String, Value>, k: &str, what: &str) -> Result<f64, String> {
    o.get(k).and_then(Value::as_f64).ok_or_else(|| format!("{what}: \"{k}\" must be a number"))
}

fn list<'a>(o: &'a Map<String, Value>, k: &str, max: usize, what: &str) -> Result<&'a [Value], String> {
    match o.get(k) {
        None => Ok(&[]),
        Some(Value::Array(a)) if a.len() <= max => Ok(a.as_slice()),
        Some(Value::Array(_)) => Err(format!("{what}: at most {max} {k}")),
        Some(_) => Err(format!("{what}: \"{k}\" must be a list")),
    }
}

fn parse_cond(v: &Value, depth: usize, what: &str) -> Result<Cond, String> {
    if depth > MAX_NESTING {
        return Err(format!("{what}: conditions nested more than {MAX_NESTING} deep"));
    }
    let o = obj(v, what)?;
    let name = o.get("condition").and_then(Value::as_str).ok_or_else(|| format!("{what}: a condition needs a \"condition\" name"))?;
    let name = short(name);
    let terms = |o: &Map<String, Value>| -> Result<Vec<Cond>, String> { list(o, "terms", MAX_CONDITIONS, what)?.iter().map(|t| parse_cond(t, depth + 1, what)).collect() };
    Ok(match name {
        "random_chance" => Cond::RandomChance(float(o, "chance", what)?),
        "random_chance_with_looting" => Cond::RandomChanceLooting { chance: float(o, "chance", what)?, per_level: float(o, "looting_multiplier", what)? },
        "killed_by_player" => Cond::KilledByPlayer,
        "entity_properties" => {
            let fire = o.get("predicate").and_then(|p| p.get("flags")).and_then(|f| f.get("is_on_fire")).and_then(Value::as_bool);
            let open_water = o.get("predicate").and_then(|p| p.get("type_specific")).and_then(|f| f.get("in_open_water")).and_then(Value::as_bool);
            match (fire, open_water) {
                (Some(b), _) => Cond::OnFire(b),
                (None, Some(b)) => Cond::OpenWater(b),
                (None, None) => return Err(format!("{what}: entity_properties here only knows predicate.flags.is_on_fire and predicate.type_specific.in_open_water")),
            }
        }
        "mob_state" => {
            let state = o.get("state").and_then(Value::as_str).ok_or_else(|| format!("{what}: mob_state needs a \"state\""))?;
            if !STATES.iter().any(|s| s.0 == state) {
                return Err(format!("{what}: the state \"{state}\" is not known ({})", STATES.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")));
            }
            Cond::State { state: state.to_string(), min: int(o, "min", i32::MIN, what)?, max: int(o, "max", i32::MAX, what)? }
        }
        "random_int" => {
            let test = o.get("test").and_then(Value::as_str).unwrap_or("eq");
            Cond::RandomInt {
                bound: int(o, "bound", 0, what)?,
                looting_bound: int(o, "looting_bound", 0, what)?,
                test: Cmp::from_key(test).ok_or_else(|| format!("{what}: the test \"{test}\" is not known (eq, ne, lt, le, gt, ge)"))?,
                value: int(o, "value", 0, what)?,
            }
        }
        "rare_drop" => Cond::RareDrop { bound: int(o, "bound", 200, what)?, threshold: int(o, "threshold", 5, what)? },
        "killed_by_skeleton" => Cond::KilledBySkeleton,
        "any_of" | "alternative" => Cond::AnyOf(terms(o)?),
        "all_of" => Cond::AllOf(terms(o)?),
        "inverted" => Cond::Inverted(Box::new(parse_cond(o.get("term").ok_or_else(|| format!("{what}: inverted needs a \"term\""))?, depth + 1, what)?)),
        other => {
            return Err(format!(
                "{what}: the condition \"{other}\" is not known (random_chance, random_chance_with_looting, killed_by_player, entity_properties, mob_state, random_int, rare_drop, killed_by_skeleton, any_of, all_of, inverted)"
            ))
        }
    })
}

fn parse_conds(o: &Map<String, Value>, what: &str) -> Result<Vec<Cond>, String> {
    list(o, "conditions", MAX_CONDITIONS, what)?.iter().map(|c| parse_cond(c, 1, what)).collect()
}

fn parse_func(v: &Value, what: &str) -> Result<Func, String> {
    let o = obj(v, what)?;
    let name = o.get("function").and_then(Value::as_str).ok_or_else(|| format!("{what}: a function needs a \"function\" name"))?;
    let name = short(name);
    let num = |k: &str, default: Option<Num>| -> Result<Num, String> {
        match o.get(k) {
            Some(v) => Num::parse(v, &format!("{what} {name}.{k}")),
            None => default.ok_or_else(|| format!("{what}: {name} needs \"{k}\"")),
        }
    };
    let kind = match name {
        "set_count" => FuncKind::SetCount { count: num("count", None)?, add: flag(o, "add", what)?, max_per_looting: int(o, "max_per_looting", 0, what)? },
        "set_data" => {
            let state = o.get("state").and_then(Value::as_str).unwrap_or("").to_string();
            if !state.is_empty() && !STATES.iter().any(|s| s.0 == state) {
                return Err(format!("{what}: the state \"{state}\" is not known ({})", STATES.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")));
            }
            let data = if state.is_empty() { num("data", None)? } else { Num::Const(0.0) };
            FuncKind::SetData { data, state }
        }
        "set_damage" => FuncKind::SetDamage { damage: num("damage", None)? },
        "enchant_randomly" => {
            let mut v = Vec::new();
            for e in list(o, "enchantments", 64, what)? {
                v.push(match e {
                    Value::String(s) => short(s).to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err(format!("{what}: enchantments are names or ids")),
                });
            }
            FuncKind::EnchantRandomly { enchantments: v }
        }
        "enchant_with_levels" => FuncKind::EnchantWithLevels { levels: num("levels", None)? },
        "looting_enchant" => FuncKind::LootingEnchant { count: if o.contains_key("count") { Some(num("count", None)?) } else { None }, always_draw: flag(o, "always_draw", what)?, limit: int(o, "limit", 0, what)? },
        "furnace_smelt" => FuncKind::FurnaceSmelt,
        other => return Err(format!("{what}: the function \"{other}\" is not known (set_count, set_data, set_damage, enchant_randomly, enchant_with_levels, looting_enchant, furnace_smelt)")),
    };
    Ok(Func { kind, conditions: parse_conds(o, what)?, once: flag(o, "once", what)? })
}

fn parse_funcs(o: &Map<String, Value>, what: &str) -> Result<Vec<Func>, String> {
    list(o, "functions", MAX_FUNCTIONS, what)?.iter().map(|f| parse_func(f, what)).collect()
}

fn parse_entry(v: &Value, what: &str) -> Result<Entry, String> {
    let o = obj(v, what)?;
    let ty = o.get("type").and_then(Value::as_str).map(short).unwrap_or(if o.contains_key("name") || o.contains_key("id") { "item" } else { "empty" });
    let kind = match ty {
        "item" => {
            let (name, id, meta) = if let Some(n) = o.get("name").and_then(Value::as_str) {
                let (id, meta) = item_names::by_name(n).ok_or_else(|| format!("{what}: \"{n}\" is not an item this game has"))?;
                (short(n).to_string(), id, meta)
            } else if let Some(id) = o.get("id").and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok()) {
                if !(1..=item_names::MAX_ID).contains(&id) {
                    return Err(format!("{what}: the item id must be 1 to {}", item_names::MAX_ID));
                }
                (item_names::name_or_fallback(id, 0), id, 0)
            } else {
                return Err(format!("{what}: an item entry needs a \"name\""));
            };
            EntryKind::Item { name, id, meta }
        }
        "empty" => EntryKind::Empty,
        "loot_table" | "table" => {
            let n = o.get("name").or_else(|| o.get("value")).and_then(Value::as_str).ok_or_else(|| format!("{what}: a loot_table entry needs a \"name\""))?;
            if n.is_empty() || n.len() > 128 || n.chars().any(char::is_control) {
                return Err(format!("{what}: the table name must be 1 to 128 characters"));
            }
            EntryKind::Table(n.to_string())
        }
        "equipment" => EntryKind::Equipment,
        other => return Err(format!("{what}: the entry type \"{other}\" is not known (item, empty, loot_table, equipment)")),
    };
    Ok(Entry { kind, weight: int(o, "weight", 1, what)?, quality: int(o, "quality", 0, what)?, conditions: parse_conds(o, what)?, functions: parse_funcs(o, what)? })
}

fn parse_experience(v: &Value) -> Result<Experience, String> {
    let what = "experience";
    if !v.is_object() {
        return Ok(Experience { amount: Num::parse(v, what)?, state: String::new(), equipment_bonus: false });
    }
    let o = obj(v, what)?;
    let state = o.get("state").and_then(Value::as_str).unwrap_or("").to_string();
    if !state.is_empty() && !STATES.iter().any(|s| s.0 == state) {
        return Err(format!("{what}: the state \"{state}\" is not known ({})", STATES.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")));
    }
    let amount = match o.get("amount") {
        Some(a) => Num::parse(a, what)?,
        None => Num::Const(0.0),
    };
    Ok(Experience { amount, state, equipment_bonus: flag(o, "equipment_bonus", what)? })
}

fn experience_json(x: &Experience) -> Value {
    let mut o = Map::new();
    if x.state.is_empty() {
        o.insert("amount".into(), x.amount.to_json());
    } else {
        o.insert("state".into(), json!(x.state));
    }
    if x.equipment_bonus {
        o.insert("equipment_bonus".into(), json!(true));
    }
    Value::Object(o)
}

fn parse_pool(v: &Value, what: &str) -> Result<Pool, String> {
    let o = obj(v, what)?;
    let entries = list(o, "entries", MAX_ENTRIES, what)?;
    Ok(Pool {
        rolls: match o.get("rolls") {
            Some(r) => Num::parse(r, &format!("{what} rolls"))?,
            None => Num::Const(1.0),
        },
        draw_single: flag(o, "draw_single", what)?,
        stage: match o.get("stage").and_then(Value::as_str) {
            None => Stage::Drops,
            Some(k) => Stage::from_key(k).ok_or_else(|| format!("{what}: the stage \"{k}\" is not known (drops, extras, final)"))?,
        },
        conditions: parse_conds(o, what)?,
        functions: parse_funcs(o, what)?,
        entries: entries.iter().enumerate().map(|(i, e)| parse_entry(e, &format!("{what} entry {}", i + 1))).collect::<Result<_, _>>()?,
    })
}

impl LootTable {
    /// Reads a table from JSON text; everything wrong is reported in words.
    pub fn parse(bytes: &[u8]) -> Result<LootTable, String> {
        if bytes.len() > MAX_JSON {
            return Err(format!("the loot table is {} bytes (the limit is {MAX_JSON})", bytes.len()));
        }
        let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not a loot table: {e}"))?;
        LootTable::from_value(&v)
    }

    pub fn from_value(v: &Value) -> Result<LootTable, String> {
        let o = obj(v, "the loot table")?;
        let mut replaces = Vec::new();
        for r in list(o, "replaces", 64, "the loot table")? {
            replaces.push(full_id(r.as_str().ok_or("\"replaces\" lists table ids")?));
        }
        let pools = list(o, "pools", MAX_POOLS, "the loot table")?;
        let t = LootTable {
            kind: o.get("type").and_then(Value::as_str).map(|t| format!("minecraft:{}", short(t))).unwrap_or_else(|| "minecraft:generic".into()),
            replaces,
            drop_singly: flag(o, "drop_singly", "the loot table")?,
            pools: pools.iter().enumerate().map(|(i, p)| parse_pool(p, &format!("pool {}", i + 1))).collect::<Result<_, _>>()?,
            experience: match o.get("experience") {
                None | Some(Value::Null) => None,
                Some(x) => Some(parse_experience(x)?),
            },
        };
        t.validate()?;
        Ok(t)
    }

    /// The first thing wrong, in words.
    pub fn validate(&self) -> Result<(), String> {
        for r in &self.replaces {
            if vanilla_kind(r).is_none() {
                return Err(format!("\"{r}\" is not a vanilla loot table this game has (see the Loot page for the list)"));
            }
        }
        if let Some(x) = &self.experience {
            if x.state.is_empty() {
                check_num(x.amount, 0.0, 100_000.0, "experience")?;
            }
        }
        for (pi, p) in self.pools.iter().enumerate() {
            let what = format!("pool {}", pi + 1);
            if !(p.rolls.lo() >= 0.0 && p.rolls.lo() <= p.rolls.hi() && p.rolls.hi() <= MAX_ROLLS) || p.rolls.lo().is_nan() || p.rolls.hi().is_nan() {
                return Err(format!("{what}: rolls must be 0 to {MAX_ROLLS}, the low end not above the high end"));
            }
            for f in &p.functions {
                if !matches!(f.kind, FuncKind::SetCount { .. }) {
                    return Err(format!("{what}: only set_count can run before the pick (a pool function)"));
                }
                if f.once {
                    return Err(format!("{what}: \"once\" is for an entry's functions"));
                }
                check_func(f, &what)?;
            }
            for c in &p.conditions {
                check_cond(c, &what)?;
            }
            for (ei, e) in p.entries.iter().enumerate() {
                let what = format!("{what} entry {}", ei + 1);
                if !(1..=MAX_WEIGHT).contains(&e.weight) {
                    return Err(format!("{what}: the weight must be 1 to {MAX_WEIGHT}"));
                }
                if let EntryKind::Item { id, meta, .. } = &e.kind {
                    if !(1..=item_names::MAX_ID).contains(id) || !(0..=32767).contains(meta) {
                        return Err(format!("{what}: item id out of range"));
                    }
                }
                for c in &e.conditions {
                    check_cond(c, &what)?;
                }
                for f in &e.functions {
                    check_func(f, &what)?;
                }
            }
        }
        Ok(())
    }

    pub fn to_value(&self) -> Value {
        let mut o = Map::new();
        o.insert("type".into(), json!(self.kind));
        if !self.replaces.is_empty() {
            o.insert("replaces".into(), json!(self.replaces));
        }
        if self.drop_singly {
            o.insert("drop_singly".into(), json!(true));
        }
        o.insert("pools".into(), Value::Array(self.pools.iter().map(pool_json).collect()));
        if let Some(x) = &self.experience {
            o.insert("experience".into(), experience_json(x));
        }
        Value::Object(o)
    }

    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(&self.to_value()).expect("a loot table serialises");
        s.push('\n');
        s
    }

    /// The tables this one points at by name (nested `loot_table` entries).
    pub fn references(&self) -> Vec<&str> {
        let mut v = Vec::new();
        for p in &self.pools {
            for e in &p.entries {
                if let EntryKind::Table(n) = &e.kind {
                    v.push(n.as_str());
                }
            }
        }
        v
    }
}

fn check_num(n: Num, lo: f64, hi: f64, what: &str) -> Result<(), String> {
    let ok = |v: f64| v.is_finite() && v >= lo && v <= hi;
    if !ok(n.lo()) || !ok(n.hi()) || n.lo() > n.hi() {
        return Err(format!("{what}: the number must be {lo} to {hi}, the low end not above the high end"));
    }
    Ok(())
}

fn check_cond(c: &Cond, what: &str) -> Result<(), String> {
    match c {
        Cond::RandomChance(p) if !(0.0..=1.0).contains(p) => Err(format!("{what}: a chance is between 0 and 1")),
        Cond::RandomChanceLooting { chance, per_level } if !(0.0..=1.0).contains(chance) || !(0.0..=1.0).contains(per_level) => Err(format!("{what}: chances are between 0 and 1")),
        Cond::RandomInt { bound, looting_bound, .. } if *bound < 1 || *bound > 100_000 || !(0..=100).contains(looting_bound) => Err(format!("{what}: random_int needs a bound of 1 to 100000")),
        Cond::RareDrop { bound, .. } if *bound < 1 || *bound > 100_000 => Err(format!("{what}: rare_drop needs a bound of 1 to 100000")),
        Cond::AnyOf(t) | Cond::AllOf(t) => t.iter().try_for_each(|c| check_cond(c, what)),
        Cond::Inverted(t) => check_cond(t, what),
        _ => Ok(()),
    }
}

fn check_func(f: &Func, what: &str) -> Result<(), String> {
    match &f.kind {
        FuncKind::SetCount { count, max_per_looting, .. } => {
            check_num(*count, -64.0, 640.0, what)?;
            if !(0..=64).contains(max_per_looting) {
                return Err(format!("{what}: max_per_looting must be 0 to 64"));
            }
        }
        FuncKind::SetData { data, .. } => check_num(*data, 0.0, 32767.0, what)?,
        FuncKind::SetDamage { damage } => check_num(*damage, 0.0, 1.0, what)?,
        FuncKind::EnchantWithLevels { levels } => check_num(*levels, 1.0, 100.0, what)?,
        FuncKind::LootingEnchant { count, limit, .. } => {
            if let Some(c) = count {
                check_num(*c, 0.0, 64.0, what)?;
            }
            if !(0..=640).contains(limit) {
                return Err(format!("{what}: the limit must be 0 (none) to 640"));
            }
        }
        FuncKind::EnchantRandomly { .. } | FuncKind::FurnaceSmelt => {}
    }
    f.conditions.iter().try_for_each(|c| check_cond(c, what))
}

// ------------------------------------------------------------------------------------------------------------------------------ write

fn cond_json(c: &Cond) -> Value {
    let mut o = Map::new();
    let mut put = |k: &str, v: Value| {
        o.insert(k.into(), v);
    };
    match c {
        Cond::RandomChance(p) => {
            put("condition", json!("minecraft:random_chance"));
            put("chance", json!(p));
        }
        Cond::RandomChanceLooting { chance, per_level } => {
            put("condition", json!("minecraft:random_chance_with_looting"));
            put("chance", json!(chance));
            put("looting_multiplier", json!(per_level));
        }
        Cond::KilledByPlayer => put("condition", json!("minecraft:killed_by_player")),
        Cond::OnFire(b) => {
            put("condition", json!("minecraft:entity_properties"));
            put("entity", json!("this"));
            put("predicate", json!({"flags": {"is_on_fire": b}}));
        }
        Cond::OpenWater(b) => {
            put("condition", json!("minecraft:entity_properties"));
            put("entity", json!("this"));
            put("predicate", json!({"type_specific": {"type": "minecraft:fishing_hook", "in_open_water": b}}));
        }
        Cond::State { state, min, max } => {
            put("condition", json!("minecraft:mob_state"));
            put("state", json!(state));
            if *min != i32::MIN {
                put("min", json!(min));
            }
            if *max != i32::MAX {
                put("max", json!(max));
            }
        }
        Cond::RandomInt { bound, looting_bound, test, value } => {
            put("condition", json!("minecraft:random_int"));
            put("bound", json!(bound));
            if *looting_bound != 0 {
                put("looting_bound", json!(looting_bound));
            }
            put("test", json!(test.key()));
            put("value", json!(value));
        }
        Cond::RareDrop { bound, threshold } => {
            put("condition", json!("minecraft:rare_drop"));
            put("bound", json!(bound));
            put("threshold", json!(threshold));
        }
        Cond::KilledBySkeleton => put("condition", json!("minecraft:killed_by_skeleton")),
        Cond::AnyOf(t) => {
            put("condition", json!("minecraft:any_of"));
            put("terms", Value::Array(t.iter().map(cond_json).collect()));
        }
        Cond::AllOf(t) => {
            put("condition", json!("minecraft:all_of"));
            put("terms", Value::Array(t.iter().map(cond_json).collect()));
        }
        Cond::Inverted(t) => {
            put("condition", json!("minecraft:inverted"));
            put("term", cond_json(t));
        }
    }
    Value::Object(o)
}

fn func_json(f: &Func) -> Value {
    let mut o = Map::new();
    let mut put = |k: &str, v: Value| {
        o.insert(k.into(), v);
    };
    match &f.kind {
        FuncKind::SetCount { count, add, max_per_looting } => {
            put("function", json!("minecraft:set_count"));
            put("count", count.to_json());
            if *add {
                put("add", json!(true));
            }
            if *max_per_looting != 0 {
                put("max_per_looting", json!(max_per_looting));
            }
        }
        FuncKind::SetData { data, state } => {
            put("function", json!("minecraft:set_data"));
            if state.is_empty() {
                put("data", data.to_json());
            } else {
                put("state", json!(state));
            }
        }
        FuncKind::SetDamage { damage } => {
            put("function", json!("minecraft:set_damage"));
            put("damage", damage.to_json());
        }
        FuncKind::EnchantRandomly { enchantments } => {
            put("function", json!("minecraft:enchant_randomly"));
            if !enchantments.is_empty() {
                put("enchantments", json!(enchantments));
            }
        }
        FuncKind::EnchantWithLevels { levels } => {
            put("function", json!("minecraft:enchant_with_levels"));
            put("levels", levels.to_json());
        }
        FuncKind::LootingEnchant { count, always_draw, limit } => {
            put("function", json!("minecraft:looting_enchant"));
            if let Some(c) = count {
                put("count", c.to_json());
            }
            if *always_draw {
                put("always_draw", json!(true));
            }
            if *limit != 0 {
                put("limit", json!(limit));
            }
        }
        FuncKind::FurnaceSmelt => put("function", json!("minecraft:furnace_smelt")),
    }
    if f.once {
        o.insert("once".into(), json!(true));
    }
    if !f.conditions.is_empty() {
        o.insert("conditions".into(), Value::Array(f.conditions.iter().map(cond_json).collect()));
    }
    Value::Object(o)
}

fn entry_json(e: &Entry) -> Value {
    let mut o = Map::new();
    match &e.kind {
        EntryKind::Item { name, .. } => {
            o.insert("type".into(), json!("minecraft:item"));
            o.insert("name".into(), json!(format!("minecraft:{name}")));
        }
        EntryKind::Empty => {
            o.insert("type".into(), json!("minecraft:empty"));
        }
        EntryKind::Table(n) => {
            o.insert("type".into(), json!("minecraft:loot_table"));
            o.insert("name".into(), json!(n));
        }
        EntryKind::Equipment => {
            o.insert("type".into(), json!("minecraft:equipment"));
        }
    }
    o.insert("weight".into(), json!(e.weight));
    if e.quality != 0 {
        o.insert("quality".into(), json!(e.quality));
    }
    if !e.conditions.is_empty() {
        o.insert("conditions".into(), Value::Array(e.conditions.iter().map(cond_json).collect()));
    }
    if !e.functions.is_empty() {
        o.insert("functions".into(), Value::Array(e.functions.iter().map(func_json).collect()));
    }
    Value::Object(o)
}

fn pool_json(p: &Pool) -> Value {
    let mut o = Map::new();
    o.insert("rolls".into(), p.rolls.to_json());
    if p.draw_single {
        o.insert("draw_single".into(), json!(true));
    }
    if p.stage != Stage::Drops {
        o.insert("stage".into(), json!(p.stage.key()));
    }
    if !p.conditions.is_empty() {
        o.insert("conditions".into(), Value::Array(p.conditions.iter().map(cond_json).collect()));
    }
    if !p.functions.is_empty() {
        o.insert("functions".into(), Value::Array(p.functions.iter().map(func_json).collect()));
    }
    o.insert("entries".into(), Value::Array(p.entries.iter().map(entry_json).collect()));
    Value::Object(o)
}

// ------------------------------------------------------------------------------------------------------------------------------ packs

/// The tables of a pack: (name = the file name without extension, table). A file that does not parse is reported.
pub fn read_pack(pack: &ContentPack) -> (Vec<(String, LootTable)>, Vec<String>) {
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (path, json) in &pack.entries {
        let Some(name) = path.strip_prefix("loot/").and_then(|r| r.strip_suffix(".json")) else { continue };
        match LootTable::parse(json) {
            Ok(t) => out.push((name.to_string(), t)),
            Err(e) => problems.push(format!("{path}: {e}")),
        }
    }
    (out, problems)
}

/// Everything a world's active packs say about loot.
#[derive(Clone, Debug, Default)]
pub struct WorldLoot {
    /// `pack_id:name` -> table, in pack order (a later pack's table of the same id replaces the earlier).
    pub tables: BTreeMap<String, LootTable>,
    /// Vanilla table id -> the id of the table that replaces it (the last pack wins).
    pub replaces: BTreeMap<String, String>,
    pub problems: Vec<String>,
}

impl WorldLoot {
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// The id of the pack table a nested `loot_table` entry `name` points at, the way the game looks it up (`LootRegistry::lookup`): the exact
    /// pack id, a vanilla id a pack replaces, or a bare name that exactly one pack table has. A vanilla default table points at nothing.
    fn resolve(&self, name: &str) -> Option<&str> {
        if let Some((k, _)) = self.tables.get_key_value(name) {
            return Some(k);
        }
        let full = full_id(name);
        if vanilla_kind(&full).is_some() {
            return self.replaces.get(&full).and_then(|id| self.tables.get_key_value(id)).map(|(k, _)| k.as_str());
        }
        if !name.contains(':') {
            let suffix = format!(":{name}");
            let mut found = self.tables.keys().filter(|k| k.ends_with(&suffix));
            if let (Some(k), None) = (found.next(), found.next()) {
                return Some(k);
            }
        }
        None
    }

    /// The tables that can reach themselves through nested `loot_table` entries (a table that points at itself, or a ring of tables). Rolling one
    /// would nest until the depth limit at every roll of every pool, so they are never used.
    pub fn cycle_members(&self) -> Vec<String> {
        let edges: BTreeMap<&str, Vec<&str>> = self.tables.iter().map(|(id, t)| (id.as_str(), t.references().into_iter().filter_map(|n| self.resolve(n)).collect())).collect();
        let mut out = Vec::new();
        for start in edges.keys() {
            let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
            let mut stack: Vec<&str> = edges[start].clone();
            while let Some(n) = stack.pop() {
                if n == *start {
                    out.push(start.to_string());
                    break;
                }
                if seen.insert(n) {
                    stack.extend(edges.get(n).into_iter().flatten().copied());
                }
            }
        }
        out
    }

    /// Drops the tables of a cycle (see `cycle_members`) with a named problem each; what pointed at them then points at a table that does not exist.
    pub fn reject_cycles(&mut self) {
        for id in self.cycle_members() {
            self.tables.remove(&id);
            self.replaces.retain(|_, t| *t != id);
            self.problems.push(format!("loot {id}: it points at itself, directly or through other tables, so it is left out"));
        }
    }
}

/// The loot tables of a world's active packs in order.
pub fn from_content(c: &crate::world::WorldContent) -> WorldLoot {
    let mut w = WorldLoot::default();
    for lp in c.active() {
        let (list, more) = read_pack(&lp.pack);
        w.problems.extend(more.into_iter().map(|m| format!("{}: {m}", lp.file)));
        for (name, t) in list {
            let id = format!("{}:{name}", lp.pack.manifest.id);
            for r in &t.replaces {
                w.replaces.insert(r.clone(), id.clone());
            }
            w.tables.insert(id, t);
        }
    }
    w.reject_cycles();
    w
}

/// The pack entry of one table (`loot/<name>.json`), to hand to `ContentPack::build` as an extra entry.
pub fn pack_entries(name: &str, table: &LootTable) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if !valid_item_name(name) {
        return Err(format!("\"{name}\" is not a usable loot table name (1 to 64 characters of a-z 0-9 _ -)"));
    }
    table.validate()?;
    let json = table.to_json();
    LootTable::parse(json.as_bytes())?;
    let mut m = BTreeMap::new();
    m.insert(format!("loot/{name}.json"), json.into_bytes());
    Ok(m)
}

/// `Smith Chest!` -> `smith_chest` (a valid name; `loot` when nothing is left).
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
        "loot".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "type": "chest",
      "replaces": ["chests/simple_dungeon"],
      "pools": [{
        "rolls": {"min": 2, "max": 4},
        "entries": [
          {"type": "minecraft:item", "name": "minecraft:iron_ingot", "weight": 10,
           "functions": [{"function": "set_count", "count": {"min": 1, "max": 5}}]},
          {"type": "empty", "weight": 5},
          {"type": "loot_table", "name": "p:other", "weight": 2},
          {"type": "item", "name": "golden_apple", "weight": 1, "unknown_key": 1,
           "conditions": [{"condition": "random_chance", "chance": 0.5}],
           "functions": [{"function": "enchant_randomly", "once": true}, {"function": "set_data", "data": 1}]}
        ]}]
    }"#;

    #[test]
    fn a_table_round_trips_through_json() {
        let t = LootTable::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(t.replaces, ["minecraft:chests/simple_dungeon"]);
        assert_eq!(t.pools[0].rolls, Num::Uniform(2.0, 4.0));
        assert_eq!(t.pools[0].entries.len(), 4);
        let again = LootTable::parse(t.to_json().as_bytes()).unwrap();
        assert_eq!(t, again);
        // and the text is stable
        assert_eq!(t.to_json(), again.to_json());
    }

    #[test]
    fn a_pack_with_loot_reads_back_byte_for_byte() {
        use crate::pack::Meta;
        let t = LootTable::parse(SAMPLE.as_bytes()).unwrap();
        let extra = pack_entries("dungeon_plus", &t).unwrap();
        let pack = ContentPack::build(&Meta { name: "Loot Pack".into(), ..Meta::default() }, "test", None, extra).unwrap();
        assert_eq!(pack.summary().loot, 1);
        assert_eq!(pack.provides(), vec![("loot", "dungeon_plus".to_string())]);
        assert!(!pack.client_facing(), "loot is server-only data: live, no restart");
        let (list, problems) = read_pack(&pack);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(list, vec![("dungeon_plus".to_string(), t)]);
        let again = crate::read(&pack.to_bytes().unwrap()).unwrap();
        assert_eq!(again.to_bytes().unwrap(), pack.to_bytes().unwrap());
        // a name that is not a file name is refused
        assert!(pack_entries("Not Ok", &LootTable::default()).is_err());
    }

    #[test]
    fn mistakes_are_named() {
        let bad = |s: &str| LootTable::parse(s.as_bytes()).unwrap_err();
        assert!(bad(r#"{"pools":[{"entries":[{"type":"item","name":"nope"}]}]}"#).contains("not an item"));
        assert!(bad(r#"{"pools":[{"entries":[{"type":"banana"}]}]}"#).contains("entry type"));
        assert!(bad(r#"{"pools":[{"entries":[{"name":"stone","functions":[{"function":"zap"}]}]}]}"#).contains("function \"zap\""));
        assert!(bad(r#"{"pools":[{"rolls":{"min":3,"max":1},"entries":[]}]}"#).contains("rolls"));
        assert!(bad(r#"{"replaces":["minecraft:chests/nothing"],"pools":[]}"#).contains("not a vanilla"));
        assert!(bad(r#"{"pools":[{"functions":[{"function":"furnace_smelt"}],"entries":[]}]}"#).contains("before the pick"));
        assert!(bad("[]").contains("JSON object"));
    }

    #[test]
    fn numbers_read_the_modern_shapes() {
        let n = |s: &str| Num::parse(&serde_json::from_str(s).unwrap(), "x").unwrap();
        assert_eq!(n("3"), Num::Const(3.0));
        assert_eq!(n(r#"{"type":"minecraft:constant","value":2}"#), Num::Const(2.0));
        assert_eq!(n(r#"{"min":1,"max":3}"#), Num::Uniform(1.0, 3.0));
        assert_eq!(n(r#"{"type":"uniform","min":0,"max":1}"#), Num::Uniform(0.0, 1.0));
    }

    #[test]
    fn stages_equipment_the_rare_gate_and_experience_round_trip() {
        let text = r#"{ "type": "minecraft:entity", "replaces": ["minecraft:entities/zombie"], "drop_singly": true,
          "experience": { "amount": {"min": 1, "max": 3}, "equipment_bonus": true },
          "pools": [
            { "entries": [ { "type": "minecraft:item", "name": "minecraft:rotten_flesh" } ] },
            { "stage": "extras", "entries": [ { "type": "minecraft:equipment" } ] },
            { "stage": "extras", "conditions": [ { "condition": "minecraft:killed_by_player" }, { "condition": "minecraft:rare_drop", "bound": 200, "threshold": 5 } ],
              "entries": [ { "type": "minecraft:item", "name": "minecraft:iron_ingot" }, { "type": "minecraft:empty" } ] },
            { "stage": "final", "conditions": [ { "condition": "minecraft:killed_by_skeleton" } ], "entries": [ { "type": "minecraft:item", "name": "item_2256" } ] } ] }"#;
        let t = LootTable::parse(text.as_bytes()).unwrap();
        assert_eq!(t.pools[0].stage, Stage::Drops);
        assert_eq!(t.pools[1].stage, Stage::Extras);
        assert_eq!(t.pools[1].entries[0].kind, EntryKind::Equipment);
        assert_eq!(t.pools[2].conditions[1], Cond::RareDrop { bound: 200, threshold: 5 });
        assert_eq!(t.pools[3].stage, Stage::Final);
        assert_eq!(t.pools[3].conditions, vec![Cond::KilledBySkeleton]);
        let x = t.experience.clone().unwrap();
        assert_eq!((x.amount, x.state.as_str(), x.equipment_bonus), (Num::Uniform(1.0, 3.0), "", true));
        let again = LootTable::parse(t.to_json().as_bytes()).unwrap();
        assert_eq!(t, again);
        // a plain number, a mob state, and the mistakes
        let n = |e: &str| LootTable::parse(format!(r#"{{"experience":{e},"pools":[]}}"#).as_bytes());
        assert_eq!(n("12").unwrap().experience.unwrap().amount, Num::Const(12.0));
        assert_eq!(n(r#"{"state":"slime_size"}"#).unwrap().experience.unwrap().state, "slime_size");
        assert!(n(r#"{"state":"nothing"}"#).unwrap_err().contains("not known"));
        assert!(LootTable::parse(br#"{"pools":[{"stage":"later","entries":[]}]}"#).unwrap_err().contains("stage"));
        assert!(LootTable::parse(br#"{"pools":[{"conditions":[{"condition":"rare_drop","bound":0}],"entries":[]}]}"#).unwrap_err().contains("rare_drop"));
    }

    #[test]
    fn a_cycle_between_tables_is_rejected_with_the_names() {
        let t = |name: &str| LootTable::parse(format!(r#"{{"pools":[{{"rolls":1000,"entries":[{{"type":"loot_table","name":"{name}"}}]}}]}}"#).as_bytes()).unwrap();
        let mut w = WorldLoot::default();
        w.tables.insert("p:a".into(), t("p:b"));
        w.tables.insert("p:b".into(), t("c")); // a bare name that exactly one table has
        w.tables.insert("p:c".into(), t("p:a"));
        w.tables.insert("p:me".into(), t("p:me"));
        w.tables.insert("p:tail".into(), t("p:a")); // points into the ring but is not in it
        w.tables.insert("p:fine".into(), LootTable::default());
        w.tables.insert("p:chest".into(), t("chests/simple_dungeon"));
        w.replaces.insert("minecraft:chests/simple_dungeon".into(), "p:me".into());
        let mut members = w.cycle_members();
        members.sort();
        assert_eq!(members, ["p:a", "p:b", "p:c", "p:me"]);
        w.reject_cycles();
        assert_eq!(w.tables.keys().map(String::as_str).collect::<Vec<_>>(), ["p:chest", "p:fine", "p:tail"]);
        assert!(w.replaces.is_empty());
        for id in ["p:a", "p:b", "p:c", "p:me"] {
            assert!(w.problems.iter().any(|p| p.contains(id) && p.contains("itself")), "{id}: {:?}", w.problems);
        }
        assert!(w.cycle_members().is_empty());
    }

    #[test]
    fn the_vanilla_ids_are_unique() {
        for (i, a) in VANILLA.iter().enumerate() {
            assert!(VANILLA.iter().skip(i + 1).all(|b| b.0 != a.0));
        }
    }
}
