//! The vanilla tables: 1.6.4's chest contents (`WeightedRandomChestContent`), mob drops (`dropFewItems`) and fishing, written as tables of
//! `mc_content::loot`. They are built from the same constants the structure generators use, so a table and its generator cannot drift, and
//! they roll with the same draws in the same order (see `crate::loot`; the proof is `tests/loot_tables_exact.rs` and the oracle tests with
//! `MC_LOOT_FORCE_TABLES=1`). The Studio's "Copy vanilla table" starts from these.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use mc_content::loot::{Cond, Entry, EntryKind, Experience, Func, FuncKind, Kind, LootTable, Num, Pool, Stage, VANILLA};

use crate::entity::Loot;

/// The table ids the game rolls itself.
pub const DUNGEON: &str = "minecraft:chests/simple_dungeon";
pub const DESERT_TEMPLE: &str = "minecraft:chests/desert_pyramid";
pub const JUNGLE_TEMPLE: &str = "minecraft:chests/jungle_temple";
pub const JUNGLE_DISPENSER: &str = "minecraft:chests/jungle_temple_dispenser";
pub const STRONGHOLD_CORRIDOR: &str = "minecraft:chests/stronghold_corridor";
pub const STRONGHOLD_CROSSING: &str = "minecraft:chests/stronghold_crossing";
pub const STRONGHOLD_LIBRARY: &str = "minecraft:chests/stronghold_library";
pub const MINESHAFT: &str = "minecraft:chests/abandoned_mineshaft";
pub const BLACKSMITH: &str = "minecraft:chests/village_blacksmith";
pub const BONUS_CHEST: &str = "minecraft:chests/spawn_bonus_chest";
pub const NETHER_FORTRESS: &str = "minecraft:chests/nether_bridge";
pub const FISHING: &str = "minecraft:gameplay/fishing";
/// `bp_fishing`: modern's catch categories (fish 85, junk 10, treasure 5) and the table of each.
pub const FISHING_MODERN: &str = "minecraft:gameplay/fishing_modern";
pub const FISHING_FISH: &str = "minecraft:gameplay/fishing/fish";
pub const FISHING_JUNK: &str = "minecraft:gameplay/fishing/junk";
pub const FISHING_TREASURE: &str = "minecraft:gameplay/fishing/treasure";

type Row = (i32, i32, i32, i32, i32);

fn uniform(lo: i32, hi: i32) -> Num {
    Num::Uniform(lo as f64, hi as f64)
}

fn set_count(lo: i32, hi: i32, per_looting: i32) -> Func {
    Func::new(FuncKind::SetCount { count: uniform(lo, hi), add: false, max_per_looting: per_looting })
}

/// 1.6.4's `if (looting > 0) count += nextInt(looting + 1)`.
fn looting() -> Func {
    Func::new(FuncKind::LootingEnchant { count: None, always_draw: false, limit: 0 })
}

/// `count += nextInt(1 + looting)`, drawn also at Looting 0.
fn looting_always() -> Func {
    Func::new(FuncKind::LootingEnchant { count: None, always_draw: true, limit: 0 })
}

fn smelt_when_burning() -> Func {
    let mut f = Func::new(FuncKind::FurnaceSmelt);
    f.conditions.push(Cond::OnFire(true));
    f
}

/// `LootEntry(item, damage, min, max, weight)`: the count is always drawn (`min + nextInt(max - min + 1)`).
fn row_entry(&(item, damage, min, max, weight): &Row) -> Entry {
    let mut e = Entry::item_id(item, damage, weight);
    e.functions.push(set_count(min, max, 0));
    e
}

/// `Item.ENCHANTED_BOOK.createLoot(random, min, max, weight)`: the enchantment is drawn when the table starts, the count at each pick.
fn book_entry(min: i32, max: i32, weight: i32) -> Entry {
    let mut e = Entry::item_id(403, 0, weight);
    let mut once = Func::new(FuncKind::EnchantRandomly { enchantments: Vec::new() });
    once.once = true;
    e.functions.push(once);
    e.functions.push(set_count(min, max, 0));
    e
}

fn chest(kind: Kind, rows: &[Row], book: Option<(i32, i32, i32)>, rolls: Num, draw_single: bool) -> LootTable {
    let mut entries: Vec<Entry> = rows.iter().map(row_entry).collect();
    if let Some((min, max, weight)) = book {
        entries.push(book_entry(min, max, weight));
    }
    LootTable { kind: kind.type_name().into(), pools: vec![Pool { rolls, draw_single, entries, ..Pool::default() }], ..LootTable::default() }
}

fn dungeon_rows() -> Vec<Row> {
    crate::item_table::DUNGEON_LOOT.iter().map(|p| (p.item, p.damage, p.min, p.max, p.weight)).collect()
}

fn item_pool(id: i32, funcs: Vec<Func>) -> Pool {
    let mut e = Entry::item_id(id, 0, 1);
    e.functions = funcs;
    Pool { entries: vec![e], ..Pool::default() }
}

fn when(mut p: Pool, c: Cond) -> Pool {
    p.conditions.push(c);
    p
}

fn mob(pools: Vec<Pool>) -> LootTable {
    LootTable { kind: Kind::Entity.type_name().into(), drop_singly: true, pools, ..LootTable::default() }
}

fn state(state: &str, min: i32, max: i32) -> Cond {
    Cond::State { state: state.into(), min, max }
}

/// An entry that is another table, with the weight and quality of a catch category.
fn category(table: &str, weight: i32, quality: i32, conditions: Vec<Cond>) -> Entry {
    Entry { kind: EntryKind::Table(table.to_string()), weight, quality, conditions, functions: Vec::new() }
}

/// Modern's `gameplay/fishing`: one pick of junk (10, quality -2), treasure (5, quality +2, only in open water) or fish (85, quality -1). Luck of the
/// Sea adds `quality * level` to each weight, so luck turns junk and fish into treasure.
fn modern_fishing() -> LootTable {
    let entries = vec![
        category(FISHING_JUNK, 10, -2, Vec::new()),
        category(FISHING_TREASURE, 5, 2, vec![Cond::OpenWater(true)]),
        category(FISHING_FISH, 85, -1, Vec::new()),
    ];
    LootTable { kind: Kind::Fishing.type_name().into(), pools: vec![Pool { entries, ..Pool::default() }], ..LootTable::default() }
}

/// `set_damage` to a fraction of the durability left (modern: 1.0 is undamaged).
fn damaged(lo: f64, hi: f64) -> Func {
    Func::new(FuncKind::SetDamage { damage: Num::Uniform(lo, hi) })
}

/// Modern's `gameplay/fishing/junk` with the items 1.6.4 has: lily pad 17, leather boots 10, leather 10, bone 10, water bottle 10, string 5, fishing
/// rod 2, bowl 10, stick 5, ink sac 1 (ten of them), tripwire hook 10, rotten flesh 10. (Bamboo does not exist here.)
fn fishing_junk() -> LootTable {
    let mut boots = Entry::item_id(301, 0, 10);
    boots.functions.push(damaged(0.0, 0.9));
    let mut rod = Entry::item_id(346, 0, 2);
    rod.functions.push(damaged(0.0, 0.9));
    let mut ink = Entry::item_id(351, 0, 1);
    ink.functions.push(Func::new(FuncKind::SetCount { count: Num::Const(10.0), add: false, max_per_looting: 0 }));
    let entries = vec![
        Entry::item_id(111, 0, 17),
        boots,
        Entry::item_id(334, 0, 10),
        Entry::item_id(352, 0, 10),
        Entry::item_id(373, 0, 10),
        Entry::item_id(287, 0, 5),
        rod,
        Entry::item_id(281, 0, 10),
        Entry::item_id(280, 0, 5),
        ink,
        Entry::item_id(131, 0, 10),
        Entry::item_id(367, 0, 10),
    ];
    LootTable { kind: Kind::Fishing.type_name().into(), pools: vec![Pool { entries, ..Pool::default() }], ..LootTable::default() }
}

/// Modern's `gameplay/fishing/treasure` with the items 1.6.4 has: name tag, saddle, bow (worn down to at most a quarter of its durability, enchanted as at level 30), fishing rod (the same)
/// and an enchanted book (level 30), each with weight 1. (The nautilus shell does not exist here.)
fn fishing_treasure() -> LootTable {
    let enchanted = || Func::new(FuncKind::EnchantWithLevels { levels: Num::Const(30.0) });
    let mut bow = Entry::item_id(261, 0, 1);
    bow.functions = vec![damaged(0.0, 0.25), enchanted()];
    let mut rod = Entry::item_id(346, 0, 1);
    rod.functions = vec![damaged(0.0, 0.25), enchanted()];
    let mut book = Entry::item_id(340, 0, 1);
    book.functions = vec![enchanted()];
    let entries = vec![Entry::item_id(421, 0, 1), Entry::item_id(329, 0, 1), bow, rod, book];
    LootTable { kind: Kind::Fishing.type_name().into(), pools: vec![Pool { entries, ..Pool::default() }], ..LootTable::default() }
}

/// The vanilla table `id`, built fresh (None for an id that is not one of [`VANILLA`]).
pub fn build(id: &str) -> Option<LootTable> {
    use crate::structure::{fortress, mineshaft, stronghold, temple, village};
    let ch = Kind::Chest;
    let table = match id {
        DUNGEON => chest(ch, &dungeon_rows(), Some((1, 1, 1)), Num::Const(8.0), false),
        DESERT_TEMPLE | JUNGLE_TEMPLE => chest(ch, &temple::TREASURE_LOOT, Some((1, 1, 1)), uniform(2, 6), false),
        JUNGLE_DISPENSER => chest(Kind::Dispenser, &temple::TRAP_LOOT, None, Num::Const(2.0), true),
        STRONGHOLD_CORRIDOR => chest(ch, &stronghold::CHEST_CORRIDOR_LOOT, Some((1, 1, 1)), uniform(2, 3), false),
        STRONGHOLD_CROSSING => chest(ch, &stronghold::ROOM_CROSSING_LOOT, Some((1, 1, 1)), uniform(1, 4), false),
        STRONGHOLD_LIBRARY => chest(ch, &stronghold::LIBRARY_LOOT, Some((1, 5, 2)), uniform(1, 4), false),
        MINESHAFT => chest(ch, &mineshaft::LOOT, Some((1, 1, 1)), uniform(3, 6), false),
        BLACKSMITH => chest(ch, &village::BLACKSMITH_LOOT, None, uniform(3, 8), false),
        BONUS_CHEST => chest(ch, &crate::feature::BONUS_LOOT_ROWS, None, Num::Const(10.0), false),
        NETHER_FORTRESS => chest(ch, &fortress::LOOT_ROWS, None, uniform(2, 5), false),
        FISHING => LootTable { kind: Kind::Fishing.type_name().into(), pools: vec![item_pool(349, Vec::new())], ..LootTable::default() },
        FISHING_MODERN => modern_fishing(),
        FISHING_FISH => LootTable { kind: Kind::Fishing.type_name().into(), pools: vec![item_pool(349, Vec::new())], ..LootTable::default() },
        FISHING_JUNK => fishing_junk(),
        FISHING_TREASURE => fishing_treasure(),
        "minecraft:entities/zombie" => mob(vec![item_pool(367, vec![set_count(0, 2, 0), looting()])]),
        "minecraft:entities/zombie_pigman" => mob(vec![item_pool(367, vec![set_count(0, 1, 1)]), item_pool(371, vec![set_count(0, 1, 1)])]),
        "minecraft:entities/skeleton" => mob(vec![item_pool(262, vec![set_count(0, 2, 1)]), item_pool(352, vec![set_count(0, 2, 1)])]),
        "minecraft:entities/wither_skeleton" => mob(vec![item_pool(263, vec![set_count(-1, 1, 1)]), item_pool(352, vec![set_count(0, 2, 1)])]),
        "minecraft:entities/creeper" => mob(vec![item_pool(289, vec![set_count(0, 2, 0), looting()])]),
        "minecraft:entities/spider" => {
            let eye = Cond::AnyOf(vec![
                Cond::RandomInt { bound: 3, looting_bound: 0, test: mc_content::loot::Cmp::Eq, value: 0 },
                Cond::RandomInt { bound: 1, looting_bound: 1, test: mc_content::loot::Cmp::Gt, value: 0 },
            ]);
            let mut eyes = item_pool(375, Vec::new());
            eyes.conditions = vec![Cond::KilledByPlayer, eye];
            mob(vec![item_pool(287, vec![set_count(0, 2, 0), looting()]), eyes])
        }
        "minecraft:entities/slime" => mob(vec![when(item_pool(341, vec![set_count(0, 2, 0), looting()]), state("slime_size", 1, 1))]),
        "minecraft:entities/magma_cube" => mob(vec![when(item_pool(378, vec![set_count(-2, 1, 0), looting()]), state("magma_cube_size", 2, i32::MAX))]),
        "minecraft:entities/ghast" => mob(vec![item_pool(370, vec![set_count(0, 1, 0), looting_always()]), item_pool(289, vec![set_count(0, 2, 0), looting_always()])]),
        "minecraft:entities/blaze" => mob(vec![when(item_pool(369, vec![set_count(0, 1, 1)]), Cond::KilledByPlayer)]),
        "minecraft:entities/enderman" => mob(vec![item_pool(368, vec![set_count(0, 1, 1)])]),
        "minecraft:entities/witch" => {
            let mut entries: Vec<Entry> = [348, 353, 331, 375, 374, 289].iter().map(|&id| Entry::item_id(id, 0, 1)).collect();
            entries.push(Entry::item_id(280, 0, 2));
            for e in &mut entries {
                e.functions.push(looting());
            }
            mob(vec![Pool { rolls: uniform(1, 3), functions: vec![set_count(0, 2, 0)], entries, ..Pool::default() }])
        }
        "minecraft:entities/chicken" => {
            let mut meat = item_pool(365, vec![smelt_when_burning()]);
            meat.rolls = Num::Const(1.0);
            mob(vec![item_pool(288, vec![set_count(0, 2, 0), looting_always()]), meat])
        }
        "minecraft:entities/pig" => mob(vec![
            item_pool(319, vec![set_count(1, 3, 0), looting_always(), smelt_when_burning()]),
            when(item_pool(329, Vec::new()), state("pig_saddled", 1, i32::MAX)),
        ]),
        "minecraft:entities/cow" => mob(vec![item_pool(334, vec![set_count(0, 2, 0), looting_always()]), item_pool(363, vec![set_count(1, 3, 0), looting_always(), smelt_when_burning()])]),
        "minecraft:entities/sheep" => {
            let mut wool = item_pool(35, vec![Func::new(FuncKind::SetData { data: Num::Const(0.0), state: "fleece_color".into() })]);
            wool.conditions.push(state("sheep_sheared", i32::MIN, 0));
            mob(vec![wool])
        }
        "minecraft:entities/squid" => mob(vec![item_pool(351, vec![set_count(1, 3, 1)])]),
        "minecraft:entities/horse" => {
            let with = |id: i32, weight: i32, lo: i32, hi: i32, funcs: Vec<Func>| {
                let mut e = Entry::item_id(id, 0, weight);
                e.conditions.push(state("horse_type", lo, hi));
                e.functions = funcs;
                e
            };
            let count = || vec![set_count(0, 2, 0), looting()];
            let mut empty = Entry { kind: EntryKind::Empty, weight: 1, quality: 0, conditions: Vec::new(), functions: Vec::new() };
            empty.conditions.push(state("horse_type", 3, 3));
            // 1.6.4 draws `nextInt(4)` first for every horse; a zombie horse gives nothing on 0
            let entries = vec![with(334, 4, 0, 2, count()), with(352, 4, 4, 4, count()), empty, with(367, 3, 3, 3, count())];
            mob(vec![Pool { draw_single: true, entries, ..Pool::default() }])
        }
        "minecraft:entities/iron_golem" => mob(vec![item_pool(38, vec![set_count(0, 2, 0)]), item_pool(265, vec![set_count(3, 5, 0)])]),
        "minecraft:entities/snow_golem" => mob(vec![item_pool(332, vec![set_count(0, 15, 0)])]),
        "minecraft:entities/wither" => mob(vec![item_pool(399, Vec::new())]),
        _ => return None,
    };
    Some(decorate(id, table))
}

fn plain(kind: EntryKind) -> Entry {
    Entry { kind, weight: 1, quality: 0, conditions: Vec::new(), functions: Vec::new() }
}

/// What a mob does at its death besides `dropFewItems` (the pools after the main drops, in the order of `LivingEntity.die`): `dropEquipment`, the
/// rare drop (`nextInt(200) - looting < 5` after a player hit it: a draw for every mob, but only a zombie, a pigman and a wither skeleton have
/// something to give), the creeper's music disc (a skeleton killed it) and the experience (`getExperiencePoints`).
fn decorate(id: &str, mut t: LootTable) -> LootTable {
    let Some(name) = id.strip_prefix("minecraft:entities/") else { return t };
    t.pools.push(Pool { stage: Stage::Extras, entries: vec![plain(EntryKind::Equipment)], ..Pool::default() });
    let rare = match name {
        // ZombieEntity.dropRareItem: an iron ingot, a carrot or a potato
        "zombie" => [265, 391, 392].iter().map(|&i| Entry::item_id(i, 0, 1)).collect(),
        // ZombiePigmanEntity.dropRareItem: a gold ingot
        "zombie_pigman" => vec![Entry::item_id(266, 0, 1)],
        // SkeletonEntity.dropRareItem of a wither skeleton: a wither skull (metadata 1)
        "wither_skeleton" => vec![Entry::item_id(397, 1, 1)],
        _ => vec![plain(EntryKind::Empty)],
    };
    t.pools.push(Pool { stage: Stage::Extras, conditions: vec![Cond::KilledByPlayer, Cond::RareDrop { bound: 200, threshold: 5 }], entries: rare, ..Pool::default() });
    if name == "creeper" {
        // CreeperEntity.die: a random music disc (`RECORD_13 + nextInt(12)`) when a skeleton killed it
        let discs = (2256..=2267).map(|i| Entry::item_id(i, 0, 1)).collect();
        t.pools.push(Pool { stage: Stage::Final, conditions: vec![Cond::KilledBySkeleton], entries: discs, ..Pool::default() });
    }
    let (amount, state, equipment_bonus) = match name {
        "slime" => (Num::Const(0.0), "slime_size", true),
        "magma_cube" => (Num::Const(0.0), "magma_cube_size", true),
        "blaze" => (Num::Const(10.0), "", true),
        "wither" => (Num::Const(50.0), "", true),
        "iron_golem" | "snow_golem" => (Num::Const(0.0), "", false),
        // animals and squid: 1 + World.random.nextInt(3)
        "chicken" | "pig" | "cow" | "sheep" | "squid" | "horse" => (uniform(1, 3), "", false),
        _ => (Num::Const(5.0), "", true),
    };
    t.experience = Some(Experience { amount, state: state.to_string(), equipment_bonus });
    t
}

/// The vanilla table `id` (shared, built once).
pub fn default(id: &str) -> Option<Arc<LootTable>> {
    static CACHE: OnceLock<HashMap<&'static str, Arc<LootTable>>> = OnceLock::new();
    CACHE.get_or_init(|| VANILLA.iter().filter_map(|v| build(v.0).map(|t| (v.0, Arc::new(t)))).collect()).get(id).cloned()
}

/// The vanilla table of a mob's drops (`None`: the mob drops nothing from a table - the dragon, the silverfish, a mob with no drops).
pub fn entity_table_id(loot: &Loot) -> Option<&'static str> {
    Some(match loot {
        Loot::None | Loot::EnderDragon | Loot::Silverfish => return None,
        Loot::Chicken => "minecraft:entities/chicken",
        Loot::Pig { .. } => "minecraft:entities/pig",
        Loot::Cow => "minecraft:entities/cow",
        Loot::Sheep { .. } => "minecraft:entities/sheep",
        Loot::Zombie => "minecraft:entities/zombie",
        Loot::Pigman => "minecraft:entities/zombie_pigman",
        Loot::Skeleton => "minecraft:entities/skeleton",
        Loot::Creeper => "minecraft:entities/creeper",
        Loot::Spider => "minecraft:entities/spider",
        Loot::Squid => "minecraft:entities/squid",
        Loot::Slime { .. } => "minecraft:entities/slime",
        Loot::MagmaCube { .. } => "minecraft:entities/magma_cube",
        Loot::Enderman => "minecraft:entities/enderman",
        Loot::Ghast => "minecraft:entities/ghast",
        Loot::Blaze => "minecraft:entities/blaze",
        Loot::WitherSkeleton => "minecraft:entities/wither_skeleton",
        Loot::IronGolem => "minecraft:entities/iron_golem",
        Loot::SnowGolem => "minecraft:entities/snow_golem",
        Loot::Wither => "minecraft:entities/wither",
        Loot::Witch => "minecraft:entities/witch",
        Loot::Horse => "minecraft:entities/horse",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vanilla_id_has_a_table_that_round_trips() {
        for (id, _, kind) in VANILLA {
            let t = build(id).unwrap_or_else(|| panic!("no table for {id}"));
            assert_eq!(t.kind, kind.type_name(), "{id}");
            t.validate().unwrap_or_else(|e| panic!("{id}: {e}"));
            let again = LootTable::parse(t.to_json().as_bytes()).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(t, again, "{id} through JSON");
            for p in &t.pools {
                for e in &p.entries {
                    if let EntryKind::Item { id: item, .. } = &e.kind {
                        assert!(crate::item::registered(*item).is_some(), "{id}: item {item} is not registered");
                    }
                }
            }
        }
    }
}
