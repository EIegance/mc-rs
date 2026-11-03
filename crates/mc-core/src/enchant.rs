//! `EnchantmentHelper` (the enchanting table's costs and picks) and the `Enchantment` classes' cost formulas,
//! categories and compatibility; the enchanting table's menu (`crate::menu`) and mobs' equipment use it.

use crate::item::ItemStack;
use mc_jvm::JavaRandom;

/// `EnchantmentCategory`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Armor,
    ArmorFeet,
    ArmorLegs,
    ArmorTorso,
    ArmorHead,
    Weapon,
    Digger,
    Bow,
    /// Luck of the Sea and Lure (`bp_fishing_enchants`).
    FishingRod,
}

/// What `EnchantmentCategory.canEnchant(item)` sees of an item: its class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ItemClass {
    Armor(u8),
    Sword,
    Tool,
    Bow,
    /// A fishing rod, while `bp_fishing_enchants` is on.
    Rod,
    Other,
}

/// The item's class and `getEnchantability()` (0 for items that have none).
pub fn item_class(id: i32) -> (ItemClass, i32) {
    match id {
        // armour: leather, chain, iron, diamond, gold (helmet, chest, legs, boots)
        298..=317 => {
            let tier = [15, 12, 9, 10, 25][((id - 298) / 4) as usize];
            (ItemClass::Armor(((id - 298) % 4) as u8), tier)
        }
        // swords: wood, stone, iron, gold, diamond
        268 | 272 | 267 | 283 | 276 => (ItemClass::Sword, tool_tier(id)),
        // shovels, pickaxes, axes
        269 | 273 | 256 | 284 | 277 | 270 | 274 | 257 | 285 | 278 | 271 | 275 | 258 | 286 | 279 => (ItemClass::Tool, tool_tier(id)),
        261 => (ItemClass::Bow, 1),
        // (`bp_fishing_enchants`: modern's rod can be enchanted at a table, enchantability 1)
        crate::bp_ext::fishing::FISHING_ROD if crate::bp_ext::fishing::enchants_active() => (ItemClass::Rod, crate::bp_ext::fishing::ROD_ENCHANTABILITY),
        340 => (ItemClass::Other, 1),
        _ => (ItemClass::Other, 0),
    }
}

fn tool_tier(id: i32) -> i32 {
    match id {
        268..=271 => 15,
        272..=275 => 5,
        267 | 256 | 257 | 258 => 14,
        283..=286 => 22,
        _ => 10,
    }
}

impl Category {
    /// `canEnchant(item)` (`ALL` is not used by any enchantment).
    pub fn can_enchant(self, id: i32) -> bool {
        self.can_enchant_class(item_class(id).0)
    }

    /// `canEnchant` of an item class: the vanilla classes, or the rework's (`ench_ext::hoes::rework_class`).
    pub fn can_enchant_class(self, class: ItemClass) -> bool {
        match class {
            ItemClass::Armor(slot) => match self {
                Category::Armor => true,
                Category::ArmorHead => slot == 0,
                Category::ArmorLegs => slot == 2,
                Category::ArmorTorso => slot == 1,
                Category::ArmorFeet => slot == 3,
                _ => false,
            },
            ItemClass::Sword => self == Category::Weapon,
            ItemClass::Tool => self == Category::Digger,
            ItemClass::Bow => self == Category::Bow,
            ItemClass::Rod => self == Category::FishingRod,
            ItemClass::Other => false,
        }
    }
}

/// The category of `Enchantment.BY_ID[id]`.
pub fn category(id: i32) -> Category {
    match id {
        2 => Category::ArmorFeet,
        0..=4 => Category::Armor,
        5 | 6 => Category::ArmorHead,
        // (LIGHT-HELMET: Illumination)
        crate::illum::ID => Category::ArmorHead,
        7 => Category::ArmorTorso,
        16..=21 => Category::Weapon,
        32..=35 => Category::Digger,
        48..=51 => Category::Bow,
        // (`bp_fishing_enchants`: Luck of the Sea, Lure)
        61 | 62 => Category::FishingRod,
        _ => panic!("enchantment {id} is not ported"),
    }
}

fn props(id: i32) -> &'static crate::item_table::EnchantmentProps {
    crate::item::enchantments_all().iter().find(|e| e.id == id).or_else(|| crate::bp_ext::fishing::props_of(id)).or((id == crate::illum::ID).then_some(&crate::illum::ROW)).expect("an enchantment")
}

/// `getType()`: the weight.
pub fn weight(id: i32) -> i32 {
    props(id).weight
}

pub fn max_level(id: i32) -> i32 {
    props(id).max_level
}

pub fn min_level(id: i32) -> i32 {
    props(id).min_level
}

/// `getMinXpRequirement(level)`.
pub fn min_xp(id: i32, level: i32) -> i32 {
    match id {
        0..=4 => [1, 10, 5, 5, 3][id as usize] + (level - 1) * [11, 8, 6, 8, 6][id as usize],
        5 => 10 * level,
        6 => 1,
        7 => 10 + 20 * (level - 1),
        16..=18 => [1, 5, 5][(id - 16) as usize] + (level - 1) * [11, 8, 8][(id - 16) as usize],
        19 => 5 + 20 * (level - 1),
        20 => 10 + 20 * (level - 1),
        21 => 15 + (level - 1) * 9,
        32 => 1 + 10 * (level - 1),
        33 => 15,
        34 => 5 + (level - 1) * 8,
        35 => 15 + (level - 1) * 9,
        48 => 1 + (level - 1) * 10,
        49 => 12 + (level - 1) * 20,
        50 | 51 => 20,
        61 | 62 => crate::bp_ext::fishing::min_xp(level),
        crate::illum::ID => crate::illum::min_xp(level),
        _ => panic!("enchantment {id} is not ported"),
    }
}

/// `getMaxXpRequirement(level)`.
pub fn max_xp(id: i32, level: i32) -> i32 {
    let base = 1 + level * 10; // super.getMinXpRequirement
    match id {
        0..=4 => min_xp(id, level) + [20, 12, 10, 12, 15][id as usize],
        5 => min_xp(id, level) + 30,
        6 => min_xp(id, level) + 40,
        7 | 19 | 20 | 21 | 32 | 33 | 34 | 35 | 61 | 62 => base + 50,
        16..=18 => min_xp(id, level) + 20,
        48 => min_xp(id, level) + 15,
        49 => min_xp(id, level) + 25,
        50 | 51 => 50,
        crate::illum::ID => crate::illum::max_xp(level),
        _ => panic!("enchantment {id} is not ported"),
    }
}

/// `a.isCompatible(b)`.
pub fn is_compatible(a: i32, b: i32) -> bool {
    match a {
        0..=4 => {
            if (0..=4).contains(&b) {
                a != b && (a == 2 || b == 2)
            } else {
                a != b
            }
        }
        16..=18 => !(16..=18).contains(&b),
        21 => a != b && b != 33,
        33 => a != b && b != 35,
        35 => a != b && b != 33,
        _ => a != b,
    }
}

/// `EnchantmentEntry`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub id: i32,
    pub level: i32,
}

/// `EnchantmentHelper.getRequiredXpLevel(random, entry, max, item)`.
pub fn required_xp_level(random: &JavaRandom, entry: i32, max: i32, item_id: i32) -> i32 {
    required_xp_level_as(random, entry, max, item_class(item_id).1)
}

/// [`required_xp_level`] for an enchantability given (the rework's hoes: `ench_ext::hoes::rework_class`).
pub fn required_xp_level_as(random: &JavaRandom, entry: i32, mut max: i32, enchantability: i32) -> i32 {
    if enchantability <= 0 {
        return 0;
    }
    if max > 15 {
        max = 15;
    }
    let v = random.next_int_bounded(8) + 1 + (max >> 1) + random.next_int_bounded(max + 1);
    if entry == 0 {
        (v / 3).max(1)
    } else if entry == 1 {
        v * 2 / 3 + 1
    } else {
        v.max(max * 2)
    }
}

/// `getAvailableEnchantmentEntries(xp, item)` as a `java.util.HashMap<Integer, _>` iterates: the buckets of the table
/// (16 slots, 32 once more than 12 were put), ids in insertion (= id) order within a bucket.
pub fn available_entries(xp: i32, item_id: i32) -> Option<Vec<Entry>> {
    available_entries_as(xp, item_id, item_class(item_id).0, &[])
}

/// [`available_entries`] for an item class given (see [`required_xp_level_as`]).
/// `extra`: enchantment ids any damageable class may also get (the rework's `table.unbreaking-any`); vanilla passes none.
pub fn available_entries_as(xp: i32, item_id: i32, class: ItemClass, extra: &[i32]) -> Option<Vec<Entry>> {
    let book = item_id == 340;
    let mut found: Vec<Entry> = Vec::new();
    for e in crate::item::enchantments_all() {
        let id = e.id;
        if book || category(id).can_enchant_class(class) || (class != ItemClass::Other && extra.contains(&id)) {
            for level in min_level(id)..=max_level(id) {
                if xp >= min_xp(id, level) && xp <= max_xp(id, level) {
                    // put replaces the value in place
                    match found.iter_mut().find(|f| f.id == id) {
                        Some(f) => f.level = level,
                        None => found.push(Entry { id, level }),
                    }
                }
            }
        }
    }
    if found.is_empty() {
        return None;
    }
    let mut cap: i32 = 16;
    while found.len() as i32 > cap * 3 / 4 {
        cap *= 2;
    }
    found.sort_by_key(|f| (f.id & (cap - 1), f.id));
    Some(found)
}

fn pick(random: &JavaRandom, entries: &[Entry]) -> Entry {
    let total: i32 = entries.iter().map(|e| weight(e.id)).sum();
    assert!(total > 0, "IllegalArgumentException");
    let mut r = random.next_int_bounded(total);
    for e in entries {
        r -= weight(e.id);
        if r < 0 {
            return *e;
        }
    }
    panic!("WeightedPicker returned null: not ported")
}

/// `getEnchantmentEntries(random, item, xpLevel)`.
pub fn enchantment_entries(random: &JavaRandom, item_id: i32, xp_level: i32) -> Option<Vec<Entry>> {
    enchantment_entries_as(random, item_id, xp_level, item_class(item_id), &[])
}

/// [`enchantment_entries`] for an item class and enchantability given, as [`item_class`] returns them.
pub fn enchantment_entries_as(random: &JavaRandom, item_id: i32, xp_level: i32, (class, enchantability): (ItemClass, i32), extra: &[i32]) -> Option<Vec<Entry>> {
    let mut e = enchantability;
    if e <= 0 {
        return None;
    }
    e /= 2;
    e = 1 + random.next_int_bounded((e >> 1) + 1) + random.next_int_bounded((e >> 1) + 1);
    let v5 = e + xp_level;
    let v6 = (random.next_float() + random.next_float() - 1.0f32) * 0.15f32;
    let mut v7 = (v5 as f32 * (1.0f32 + v6) + 0.5f32).floor() as i32;
    if v7 < 1 {
        v7 = 1;
    }
    let mut map = available_entries_as(v7, item_id, class, extra)?;
    let first = pick(random, &map);
    let mut out = vec![first];
    let mut v11 = v7;
    while random.next_int_bounded(50) <= v11 {
        map.retain(|m| out.iter().all(|o| is_compatible(o.id, m.id)));
        if !map.is_empty() {
            out.push(pick(random, &map));
        }
        v11 >>= 1;
    }
    Some(out)
}

/// `ItemStack.addEnchantment(enchantment, level)`: `lvl` goes through `(byte)`.
pub fn add_enchantment(stack: &mut ItemStack, id: i32, level: i32) {
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    let tag = stack.nbt.get_or_insert_with(NbtCompound::new);
    if !tag.contains("ench") {
        tag.put("ench", Nbt::List(NbtList::new()));
    }
    let mut list = match tag.get("ench") {
        Some(Nbt::List(l)) => l.clone(),
        _ => panic!("ClassCastException: an ench tag that is not a list is not ported"),
    };
    let mut c = NbtCompound::new();
    c.put("id", Nbt::Short(id as i16));
    c.put("lvl", Nbt::Short(level as i8 as i16));
    list.add(Nbt::Compound(c));
    tag.put("ench", Nbt::List(list));
}

/// `EnchantedBookItem.addEnchantment(stack, entry)`: into `StoredEnchantments` (a better level replaces the lower one
/// of the same enchantment).
pub fn add_stored_enchantment(stack: &mut ItemStack, id: i32, level: i32) {
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    let mut list = match stack.nbt.as_ref().and_then(|t| t.get("StoredEnchantments")) {
        Some(Nbt::List(l)) => l.clone(),
        None => NbtList::new(),
        Some(_) => panic!("ClassCastException: a StoredEnchantments tag that is not a list is not ported"),
    };
    let mut fresh = true;
    for e in list.elements.iter_mut() {
        let Nbt::Compound(c) = e else { panic!("ClassCastException: a stored enchantment that is not a compound is not ported") };
        let short = |c: &NbtCompound, k: &str| match c.get(k) {
            Some(Nbt::Short(v)) => *v as i32,
            None => 0,
            _ => panic!("a stored enchantment tag of another type is not ported"),
        };
        if short(c, "id") == id {
            if short(c, "lvl") < level {
                c.put("lvl", Nbt::Short(level as i16));
            }
            fresh = false;
            break;
        }
    }
    if fresh {
        let mut c = NbtCompound::new();
        c.put("id", Nbt::Short(id as i16));
        c.put("lvl", Nbt::Short(level as i16));
        list.add(Nbt::Compound(c));
    }
    let tag = stack.nbt.get_or_insert_with(NbtCompound::new);
    tag.put("StoredEnchantments", Nbt::List(list));
}

/// `ItemStack.isEnchantable()`: `item.isEnchantable(stack)` (a stack of one that can take damage; a book of one; an
/// enchanted book never) and no `ench` tag yet.
pub fn is_enchantable(stack: &ItemStack) -> bool {
    let p = crate::item::by_id(stack.id).expect("NullPointerException: unregistered item");
    let item_ok = match stack.id {
        340 => stack.size == 1,
        403 => false,
        _ => p.max_stack_size == 1 && p.max_damage > 0 && !p.has_custom_data,
    };
    item_ok && !stack.nbt.as_ref().is_some_and(|t| t.contains("ench"))
}

/// `EnchantmentHelper.addRandomEnchantment(random, item, xpLevel)`: a book becomes an enchanted book, which gets every
/// entry (stored); anything else gets them as `ench`.
pub fn add_random_enchantment(random: &JavaRandom, stack: &mut ItemStack, xp_level: i32) {
    let entries = enchantment_entries(random, stack.id, xp_level);
    let book = stack.id == 340;
    if book {
        stack.id = 403;
    }
    if let Some(entries) = entries {
        for e in entries {
            if book {
                add_stored_enchantment(stack, e.id, e.level);
            } else {
                add_enchantment(stack, e.id, e.level);
            }
        }
    }
}
