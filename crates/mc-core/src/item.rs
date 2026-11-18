//! Items as data (`ItemStack`), enchanted-book loot and loot tables (`LootEntry`, `WeightedPicker`), bug-for-bug.
//! The static registries come from the original (`item_table.rs`, generated; checked by `oracle_items`).
//!
//! Extending (mod system, planned, item 3): mod items get ids allocated per world outside the vanilla ones (item ids
//! below 4096 are block items; vanilla's last item is 2267). Mod data on a stack goes in tag keys that contain `:`
//! (`"mymod:key"`). No vanilla key does, so a vanilla export strips them by that rule alone.

use crate::item_table::{EnchantmentProps, ItemProps, LootProps, DUNGEON_LOOT, ITEMS};
use crate::math_helper;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use mc_jvm::JavaRandom;

/// `Item.ENCHANTED_BOOK`.
pub const ENCHANTED_BOOK: i32 = 403;

/// The huge mushroom items while `bp_mushroom_silk` is on: the vanilla entries with subtypes (`has_custom_data`), so stacks of damage 14 (cap)
/// and 15 (stem) stay apart and place and draw as what they are.
static MUSHROOM_SUBTYPE_ITEMS: [ItemProps; 2] = [
    ItemProps { id: 99, max_stack_size: 64, max_damage: 0, has_custom_data: true },
    ItemProps { id: 100, max_stack_size: 64, max_damage: 0, has_custom_data: true },
];

/// The sponge item while `bp_sponge` is on: damage 1 is the wet sponge, which stays apart from the dry ones in a stack.
static SPONGE_SUBTYPE_ITEM: ItemProps = ItemProps { id: 19, max_stack_size: 64, max_damage: 0, has_custom_data: true };

/// The dirt item while `bp_coarse_dirt` is on: damage 1 is coarse dirt, which stays apart from the dirt in a stack.
static DIRT_SUBTYPE_ITEM: ItemProps = ItemProps { id: 3, max_stack_size: 64, max_damage: 0, has_custom_data: true };

/// `Item.BY_ID[id]` of an item this build registers (None for every other id: null in the original).
pub fn registered(id: i32) -> Option<&'static ItemProps> {
    if (id == 99 || id == 100) && crate::bp_ext::mushroom::subtypes() {
        return Some(&MUSHROOM_SUBTYPE_ITEMS[(id - 99) as usize]);
    }
    if id == 3 && crate::bp_ext::coarse_dirt::active() {
        return Some(&DIRT_SUBTYPE_ITEM);
    }
    if id == 19 && crate::bp_ext::sponge::active() {
        return Some(&SPONGE_SUBTYPE_ITEM);
    }
    match ITEMS.binary_search_by_key(&id, |p| p.id) {
        Ok(i) => Some(&ITEMS[i]),
        // (the backports' block items, 200..=231, in `bp_ext::blocks`)
        // (CUSTOM-ART's blocks and items, `custom_art`)
        Err(_) if crate::fallback::lacks_item(id) => None,
        Err(_) => crate::bp_ext::blocks::item_props(id).or_else(|| crate::custom_art::item_props(id)).or_else(|| crate::sonar::item_props(id)),
    }
}

/// The item of `id` for the simulation: [`registered`], else for an id outside vanilla that this build lacks (a newer build's item in a chest, an inventory or
/// on the ground) the placeholder [`crate::fallback::UNKNOWN_ITEM`] (stacks to 64, raw damage kept, no behaviour), so no stack operation panics on it and
/// the stack is saved back unchanged. `None` for the vanilla gaps (422..2255, 2268..2299) and ids above 32000, as before.
#[inline]
pub fn by_id(id: i32) -> Option<&'static ItemProps> {
    registered(id).or_else(|| crate::fallback::unknown_item_ref(id))
}

/// `Enchantment.ALL`.
pub fn enchantments_all() -> &'static [EnchantmentProps] {
    // (`bp_fishing_enchants`: Luck of the Sea and Lure after the 22 of 1.6.4 while the switch is on)
    // (LIGHT-HELMET: Illumination after those while its switch is on)
    crate::illum::extend(crate::bp_ext::fishing::enchantments_all())
}

/// `ItemStack`: id, size (count), metadata (damage) and the optional tag.
#[derive(Clone, Debug)]
pub struct ItemStack {
    pub id: i32,
    pub size: i32,
    pub metadata: i32,
    pub nbt: Option<NbtCompound>,
}

impl ItemStack {
    /// `new ItemStack(id, size, metadata)` (negative metadata becomes 0).
    pub fn new(id: i32, size: i32, metadata: i32) -> Self {
        Self { id, size, metadata: metadata.max(0), nbt: None }
    }

    /// `copy()`: the tag is deep-copied.
    pub fn copy(&self) -> Self {
        Self { id: self.id, size: self.size, metadata: self.metadata, nbt: self.nbt.as_ref().map(|n| n.copy()) }
    }

    /// `getMaxSize()` -> `Item.BY_ID[id].getMaxStackSize()` (NullPointerException for unregistered ids).
    pub fn max_size(&self) -> i32 {
        by_id(self.id).expect("NullPointerException: unregistered item").max_stack_size
    }

    /// `getMaxDamage()` -> `Item.BY_ID[id].getMaxDamage()`.
    pub fn max_damage(&self) -> i32 {
        by_id(self.id).expect("NullPointerException: unregistered item").max_damage
    }

    /// `writeNbt(nbt)`: id (short), Count (byte), Damage (short), tag.
    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.put("id", Nbt::Short(self.id as i16));
        nbt.put("Count", Nbt::Byte(self.size as i8));
        nbt.put("Damage", Nbt::Short(self.metadata as i16));
        if let Some(tag) = &self.nbt {
            nbt.put("tag", Nbt::Compound(tag.clone()));
        }
    }
}

/// `LootEntry`: a stack template, min / max count and its `WeightedPicker` weight.
#[derive(Clone, Debug)]
pub struct LootEntry {
    pub item: ItemStack,
    pub min: i32,
    pub max: i32,
    pub weight: i32,
}

impl LootEntry {
    pub fn from_props(p: &LootProps) -> Self {
        Self { item: ItemStack::new(p.item, 1, p.damage), min: p.min, max: p.max, weight: p.weight }
    }
}

/// `DungeonFeature.LOOT_ENTRIES`.
pub fn dungeon_loot() -> Vec<LootEntry> {
    DUNGEON_LOOT.iter().map(LootEntry::from_props).collect()
}

/// `WeightedPicker.pick(random, entries)`: total weight (must be > 0), `nextInt(total)`, then the first entry that
/// takes the remainder below 0 (None if none does: null in the original).
pub fn weighted_pick<'a>(random: &JavaRandom, entries: &'a [LootEntry]) -> Option<&'a LootEntry> {
    let total = entries.iter().fold(0i32, |a, e| a.wrapping_add(e.weight));
    assert!(total > 0, "IllegalArgumentException (WeightedPicker total weight {total})");
    let mut r = random.next_int_bounded(total);
    for e in entries {
        r -= e.weight;
        if r < 0 {
            return Some(e);
        }
    }
    None
}

/// `LootEntry.addLoot(random, entries, inventory, amount)`: `amount` picks; each places a stack of
/// min..=max (or that many single items when above the item's max stack size) into random slots, overwriting what
/// is there (vanilla). `set_item(slot, stack)` is the inventory's `setItem`.
pub fn add_loot(
    random: &JavaRandom,
    entries: &[LootEntry],
    inventory_size: i32,
    amount: i32,
    mut set_item: impl FnMut(i32, ItemStack),
) {
    for _ in 0..amount {
        let e = weighted_pick(random, entries).expect("NullPointerException: no loot entry picked");
        let count = e.min + random.next_int_bounded(e.max - e.min + 1);
        if e.item.max_size() >= count {
            let mut s = e.item.copy();
            s.size = count;
            set_item(random.next_int_bounded(inventory_size), s);
        } else {
            for _ in 0..count {
                let mut s = e.item.copy();
                s.size = 1;
                set_item(random.next_int_bounded(inventory_size), s);
            }
        }
    }
}

/// `EnchantedBookItem.createLoot(random)` = `createLoot(random, 1, 1, 1)`: a random enchantment of `Enchantment.ALL`
/// at a random level in its range, stored in a fresh enchanted book (`StoredEnchantments`).
pub fn enchanted_book_loot(random: &JavaRandom) -> LootEntry {
    enchanted_book_loot_with(random, 1, 1, 1)
}

/// `EnchantedBookItem.createLoot(random, minItemChance, maxItemChance, weight)`.
pub fn enchanted_book_loot_with(random: &JavaRandom, min: i32, max: i32, weight: i32) -> LootEntry {
    let all = enchantments_all();
    let e = &all[random.next_int_bounded(all.len() as i32) as usize];
    let mut stack = ItemStack::new(ENCHANTED_BOOK, 1, 0);
    let level = math_helper::next_int(random, e.min_level, e.max_level);
    enchanted_book_add(&mut stack, e.id, level);
    LootEntry { item: stack, min, max, weight }
}

/// `EnchantedBookItem.addEnchantment(stack, entry)`: raises the level of a stored entry with the same id, or appends
/// `{id, lvl}` (shorts); then (re)puts the list as `StoredEnchantments` in the stack's tag.
pub(crate) fn enchanted_book_add(stack: &mut ItemStack, id: i32, level: i32) {
    let mut list = match stack.nbt.as_ref().and_then(|n| n.get("StoredEnchantments")) {
        Some(Nbt::List(l)) => l.clone(),
        _ => NbtList::new(),
    };
    let mut add = true;
    for e in list.elements.iter_mut() {
        if let Nbt::Compound(c) = e {
            let short = |c: &NbtCompound, k: &str| match c.get(k) {
                Some(Nbt::Short(v)) => *v as i32,
                _ => 0,
            };
            if short(c, "id") == id {
                if short(c, "lvl") < level {
                    c.put("lvl", Nbt::Short(level as i16));
                }
                add = false;
                break;
            }
        }
    }
    if add {
        let mut c = NbtCompound::new();
        c.put("id", Nbt::Short(id as i16));
        c.put("lvl", Nbt::Short(level as i16));
        list.add(Nbt::Compound(c));
    }
    let tag = stack.nbt.get_or_insert_with(NbtCompound::new);
    tag.put("StoredEnchantments", Nbt::List(list));
}
