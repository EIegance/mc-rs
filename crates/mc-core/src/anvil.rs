//! `AnvilMenu.updateResult()` (D164): the cost formula, the repair with materials, the combination of two items and their
//! enchantments, the rename, the 40-level limit and the prior-work penalty (`RepairCost`), bug-for-bug; and the `ItemStack`
//! helpers it uses (`RepairCost`, the custom name, the enchantment lists as `LinkedHashMap`s).

use crate::enchant;
use crate::item::{self, ItemStack};
use crate::nbt::{Nbt, NbtCompound, NbtList};

const ENCHANTED_BOOK: i32 = 403;

/// An enchantment map as `EnchantmentHelper.getEnchantments` returns it: a `LinkedHashMap<Integer, Integer>`.
pub type EnchMap = Vec<(i32, i32)>;

pub(crate) fn map_get(m: &EnchMap, k: i32) -> Option<i32> {
    m.iter().find(|e| e.0 == k).map(|e| e.1)
}

/// `LinkedHashMap.put`: a known key keeps its place.
pub(crate) fn map_put(m: &mut EnchMap, k: i32, v: i32) {
    match m.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => m.push((k, v)),
    }
}

pub fn is_damageable(id: i32) -> bool {
    item::by_id(id).expect("NullPointerException: unregistered item").max_damage > 0
}

pub fn max_damage(id: i32) -> i32 {
    item::by_id(id).expect("NullPointerException: unregistered item").max_damage
}

/// `tier.getRepairIngredient()` of a sword, a shovel, a pickaxe, an axe or a piece of armour (hoes are `Item`s with none).
pub(crate) fn repair_ingredient(id: i32) -> Option<i32> {
    Some(match id {
        // swords, shovels, pickaxes, axes by tier: wood (planks), stone (cobblestone), iron, diamond, gold
        268..=271 => 5,
        272..=275 => 4,
        267 | 256 | 257 | 258 => 265,
        276..=279 => 264,
        283..=286 => 266,
        // armour: cloth, chain, iron, diamond, gold
        298..=301 => 334,
        302..=309 => 265,
        310..=313 => 264,
        314..=317 => 266,
        _ => return None,
    })
}

/// `Item.isRepairable(stack, ingredient)`.
pub fn is_repairable(stack_id: i32, ingredient_id: i32) -> bool {
    repair_ingredient(stack_id) == Some(ingredient_id)
}

/// `new NbtCompound("tag")`: the tag `setName` and `setRepairCost` make when the stack has none.
fn named_tag() -> NbtCompound {
    let mut t = NbtCompound::new();
    t.name = mc_jvm::JString::from("tag");
    t
}

/// `ItemStack.getRepairCost()`.
pub fn repair_cost(s: &ItemStack) -> i32 {
    s.nbt.as_ref().and_then(|t| t.get_int("RepairCost")).unwrap_or(0)
}

/// `ItemStack.setRepairCost(cost)`.
pub fn set_repair_cost(s: &mut ItemStack, cost: i32) {
    s.nbt.get_or_insert_with(named_tag).put("RepairCost", Nbt::Int(cost));
}

/// `ItemStack.hasCustomHoverName()`.
pub fn has_custom_hover_name(s: &ItemStack) -> bool {
    s.nbt.as_ref().and_then(|t| t.get_compound("display")).is_some_and(|d| d.contains("Name"))
}

/// `ItemStack.getHoverName()` where the stack has a custom name.
pub fn custom_hover_name(s: &ItemStack) -> Option<String> {
    s.nbt.as_ref().and_then(|t| t.get_compound("display")).and_then(|d| d.get_string("Name")).map(|n| n.to_string())
}

/// `ItemStack.setName(name)`.
pub fn set_name(s: &mut ItemStack, name: &str) {
    let tag = s.nbt.get_or_insert_with(named_tag);
    if !tag.contains("display") {
        tag.put("display", Nbt::Compound(NbtCompound::new()));
    }
    tag.get_compound_mut("display").expect("display").put("Name", Nbt::String(mc_jvm::JString::from(name)));
}

/// `ItemStack.resetHoverName()`.
pub fn reset_hover_name(s: &mut ItemStack) {
    let Some(tag) = s.nbt.as_mut() else { return };
    if !tag.contains("display") {
        return;
    }
    let empty = {
        let d = tag.get_compound_mut("display").expect("display");
        d.remove("Name");
        d.is_empty()
    };
    if empty {
        tag.remove("display");
        if tag.is_empty() {
            s.nbt = None;
        }
    }
}

/// `EnchantedBookItem.getStoredEnchantments(stack)`.
pub(crate) fn stored_enchantments(s: &ItemStack) -> NbtList {
    match s.nbt.as_ref().and_then(|t| t.get("StoredEnchantments")) {
        Some(Nbt::List(l)) => l.clone(),
        None => NbtList::new(),
        Some(_) => panic!("ClassCastException: a StoredEnchantments tag that is not a list is not ported"),
    }
}

/// `EnchantmentHelper.getEnchantments(stack)`.
pub fn get_enchantments(s: &ItemStack) -> EnchMap {
    let list = if s.id == ENCHANTED_BOOK {
        Some(stored_enchantments(s))
    } else {
        match s.nbt.as_ref().and_then(|t| t.get("ench")) {
            Some(Nbt::List(l)) => Some(l.clone()),
            None => None,
            Some(_) => panic!("ClassCastException: an ench tag that is not a list is not ported"),
        }
    };
    let mut m = EnchMap::new();
    if let Some(l) = list {
        for e in &l.elements {
            let Nbt::Compound(c) = e else { panic!("ClassCastException: an enchantment that is not a compound is not ported") };
            let short = |k: &str| match c.get(k) {
                Some(Nbt::Short(v)) => *v as i32,
                None => 0,
                _ => panic!("an enchantment tag of another type is not ported"),
            };
            map_put(&mut m, short("id"), short("lvl"));
        }
    }
    m
}

/// `EnchantmentHelper.setEnchantments(map, stack)`.
pub fn set_enchantments(m: &EnchMap, s: &mut ItemStack) {
    let mut list = NbtList::new();
    for &(id, lvl) in m {
        let mut c = NbtCompound::new();
        c.put("id", Nbt::Short(id as i16));
        c.put("lvl", Nbt::Short(lvl as i16));
        list.add(Nbt::Compound(c));
        if s.id == ENCHANTED_BOOK {
            enchant::add_stored_enchantment(s, id, lvl);
        }
    }
    if !list.elements.is_empty() {
        if s.id != ENCHANTED_BOOK {
            s.nbt.get_or_insert_with(NbtCompound::new).put("ench", Nbt::List(list));
        }
    } else if let Some(t) = s.nbt.as_mut() {
        t.remove("ench");
    }
}

/// `Enchantment.canEnchant(stack)` with its overrides (damage: axes too; efficiency and silk touch: shears; thorns: any
/// armour; unbreaking: anything that takes damage).
pub fn can_enchant(ench: i32, s: &ItemStack) -> bool {
    let is_armor = (298..=317).contains(&s.id);
    let is_axe = matches!(s.id, 258 | 271 | 275 | 279 | 286);
    match ench {
        16..=18 if is_axe => true,
        32 | 33 if s.id == 359 => true,
        7 if is_armor => true,
        34 if is_damageable(s.id) => true,
        _ => enchant::category(ench).can_enchant(s.id),
    }
}

/// The per-level cost weight of an enchantment (`getType()`: its rarity weight), as the two switches of `updateResult`
/// map it (very rare 1: 8, rare 2: 4, uncommon 5: 2, common 10: 1, else 0).
pub(crate) fn weight_cost(ench: i32) -> i32 {
    match enchant::weight(ench) {
        1 => 8,
        2 => 4,
        5 => 2,
        10 => 1,
        _ => 0,
    }
}

/// Java 8's `Character.isWhitespace(char)` (Unicode 6.2): the space, line and paragraph separators except the no-break ones
/// (U+00A0, U+2007, U+202F), the controls U+0009..U+000D and U+001C..U+001F. Not Rust's `char::is_whitespace`: that counts the
/// no-break spaces and U+0085 and not U+001C..U+001F and U+180E (a space separator before Unicode 6.3).
pub(crate) fn java_is_whitespace(c: char) -> bool {
    matches!(c as u32, 0x09..=0x0D | 0x1C..=0x20 | 0x1680 | 0x180E | 0x2000..=0x2006 | 0x2008..=0x200A | 0x2028 | 0x2029 | 0x205F | 0x3000)
}

/// `StringUtils.isBlank` (`Character.isWhitespace` of every char).
pub(crate) fn is_blank(s: &Option<String>) -> bool {
    s.as_ref().is_none_or(|s| s.chars().all(java_is_whitespace))
}

/// `ItemStack.getHoverName()` of a stack without a custom name: `Item.getName(stack)`, the English name (the table is the
/// recorded `getDisplayName`; the items that override `getName` are handled here or not ported).
pub fn default_hover_name(s: &ItemStack) -> String {
    match s.id {
        // WrittenBookItem.getName: the title
        387 => match s.nbt.as_ref().and_then(|t| t.get("title")) {
            Some(Nbt::String(t)) => t.to_string(),
            None => crate::item_display_names::display_name(s.id, s.metadata),
            Some(_) => panic!("ClassCastException: a written book whose title is not a string is not ported"),
        },
        373 => potion_name(s),
        // SpawnEggItem.getName: "Spawn" and the entity's name (an unregistered metadata has none)
        383 => {
            let mut n = crate::lang_names::translate("item.monsterPlacer.name").trim().to_string();
            if let Some(key) = crate::lang_names::entity_key(s.metadata) {
                n = format!("{n} {}", crate::lang_names::translate(&format!("entity.{key}.name")));
            }
            n
        }
        // SkullItem.getName: a player head with an owner (the owner's name in "%s's Head")
        397 if s.metadata == 3 && s.nbt.as_ref().is_some_and(|t| t.contains("SkullOwner")) => match s.nbt.as_ref().and_then(|t| t.get("SkullOwner")) {
            Some(Nbt::String(o)) => crate::lang_names::translate("item.skull.player.name").replace("%s", &o.to_string()),
            _ => panic!("ClassCastException: a SkullOwner that is not a string is not ported"),
        },
        _ => crate::item_display_names::display_name(s.id, s.metadata),
    }
}

/// `PotionItem.getName(stack)`.
fn potion_name(s: &ItemStack) -> String {
    use crate::lang_names::{effect_key, translate, POTION_PREFIXES};
    let meta = s.metadata;
    if meta == 0 {
        return translate("item.emptyPotion.name").trim().to_string();
    }
    let mut prefix = String::new();
    if crate::potion::is_splash(meta) {
        prefix = format!("{} ", translate("potion.prefix.grenade").trim());
    }
    // (`getPotionEffects(stack)`: the custom effects when the tag has them, else the damage value's)
    if let Some(first) = crate::world::World::potion_effects_of(s).and_then(|e| e.first().cloned()) {
        let key = effect_key(first.id).expect("NullPointerException: StatusEffect.BY_ID") ;
        return format!("{prefix}{}", translate(&format!("{key}.postfix")).trim());
    }
    // PotionHelper.getPrefix: buildPotionId(metadata, 5, 4, 3, 2, 1)
    let bit = |f: i32| i32::from(meta & (1 << f) != 0);
    let idx = bit(5) << 4 | bit(4) << 3 | bit(3) << 2 | bit(2) << 1 | bit(1);
    format!("{} {}", translate(POTION_PREFIXES[idx as usize]).trim(), translate("item.potion.name").trim())
}

/// The state `AnvilMenu` keeps besides its slots.
#[derive(Clone, Debug, Default)]
pub struct AnvilState {
    pub repair_cost: i32,
    pub min_repair_item_count: i32,
    pub item_name: Option<String>,
    /// The player's `xpLevel` (kept up to date by the caller before each click: `canPickUp` reads it).
    pub xp_level: i32,
    /// The enchanting rework (ENCH-5): the last refusal text told to the player, so an unchanged refusal is not repeated at every
    /// recomputation of the result. Never touched with the extension off.
    pub last_notice: Option<String>,
}

/// `AnvilMenu.updateResult()`: the result for the two inputs; None where the method sets none. The second value tells
/// whether the method reached its end (`updateListeners()` is called there).
pub fn update_result(st: &mut AnvilState, in0: &Option<ItemStack>, in1: &Option<ItemStack>, creative: bool) -> (Option<ItemStack>, bool) {
    update_result_cap(st, in0, in1, creative, true)
}

/// [`update_result`] for the enchanting rework (`ench_ext::anvil`): `cap == false` leaves out the one rule that refuses a result
/// costing 40 levels or more (`!creative`); everything else, the order of every branch included, is the same code. `cap == true`
/// is vanilla's `updateResult` exactly.
pub fn update_result_cap(st: &mut AnvilState, in0: &Option<ItemStack>, in1: &Option<ItemStack>, creative: bool, cap: bool) -> (Option<ItemStack>, bool) {
    update_result_with(st, in0, in1, creative, cap, can_enchant, false)
}

/// [`update_result_cap`] with the enchantment applicability given (the rework's hoes: `ench_ext::hoes::can_enchant`; vanilla passes
/// [`can_enchant`]) and `keep_levels` (the rework's bonus books: a level above the vanilla maximum is not clamped, only never raised
/// further by combining equal levels).
pub(crate) fn update_result_with(
    st: &mut AnvilState,
    in0: &Option<ItemStack>,
    in1: &Option<ItemStack>,
    creative: bool,
    cap: bool,
    applicable: fn(i32, &ItemStack) -> bool,
    keep_levels: bool,
) -> (Option<ItemStack>, bool) {
    st.repair_cost = 0;
    let mut var2 = 0;
    let mut var4 = 0;
    let Some(var1) = in0 else { return (None, false) };
    let mut var5 = var1.copy();
    let var6 = in1;
    let mut var7 = get_enchantments(&var5);
    let mut var8 = false;
    let mut var19 = repair_cost(var1) + var6.as_ref().map_or(0, repair_cost);
    st.min_repair_item_count = 0;
    if let Some(var6) = var6 {
        var8 = var6.id == ENCHANTED_BOOK && !stored_enchantments(var6).elements.is_empty();
        if is_damageable(var5.id) && is_repairable(var5.id, var6.id) {
            let mut var21 = var5.metadata.min(max_damage(var5.id) / 4);
            if var21 <= 0 {
                return (None, false);
            }
            let mut var24 = 0;
            while var21 > 0 && var24 < var6.size {
                let var29 = var5.metadata - var21;
                var5.metadata = var29.max(0);
                var2 += 1.max(var21 / 100) + var7.len() as i32;
                var21 = var5.metadata.min(max_damage(var5.id) / 4);
                var24 += 1;
            }
            st.min_repair_item_count = var24;
        } else {
            if !var8 && (var5.id != var6.id || !is_damageable(var5.id)) {
                return (None, false);
            }
            if is_damageable(var5.id) && !var8 {
                let var9 = max_damage(var1.id) - var1.metadata;
                let var10 = max_damage(var6.id) - var6.metadata;
                let var11 = var10 + max_damage(var5.id) * 12 / 100;
                let var12 = var9 + var11;
                let mut var13 = max_damage(var5.id) - var12;
                if var13 < 0 {
                    var13 = 0;
                }
                if var13 < var5.metadata {
                    var5.metadata = var13.max(0);
                    var2 += 1.max(var11 / 100);
                }
            }
            let var20 = get_enchantments(var6);
            for &(var28, var14_start) in &var20 {
                let var33 = map_get(&var7, var28).unwrap_or(0);
                let mut var14 = var14_start;
                let mut var36 = if var33 == var14 {
                    var14 += 1;
                    var14
                } else {
                    var14.max(var33)
                };
                let var15 = var36 - var33;
                let mut var16 = applicable(var28, var1);
                if creative || var1.id == ENCHANTED_BOOK {
                    var16 = true;
                }
                for &(var18, _) in &var7 {
                    if var18 != var28 && !enchant::is_compatible(var28, var18) {
                        var16 = false;
                        var2 += var15;
                    }
                }
                if var16 {
                    // (the rework, `keep_levels`: a level above the vanilla maximum that an input already holds is kept, never raised)
                    let limit = if keep_levels { enchant::max_level(var28).max(var33).max(var14_start) } else { enchant::max_level(var28) };
                    if var36 > limit {
                        var36 = limit;
                    }
                    map_put(&mut var7, var28, var36);
                    let mut var38 = weight_cost(var28);
                    if var8 {
                        var38 = 1.max(var38 / 2);
                    }
                    var2 += var38 * var15;
                }
            }
        }
    }
    let name = st.item_name.clone();
    if is_blank(&name) {
        if has_custom_hover_name(var1) {
            var4 = if is_damageable(var1.id) { 7 } else { var1.size * 5 };
            var2 += var4;
            reset_hover_name(&mut var5);
        }
    } else {
        let name = name.expect("a name");
        // `!itemName.equals(var1.getHoverName())`: the custom name, else the item's English name
        let equals = match custom_hover_name(var1) {
            Some(n) => n == name,
            None => default_hover_name(var1) == name,
        };
        if !equals {
            var4 = if is_damageable(var1.id) { 7 } else { var1.size * 5 };
            var2 += var4;
            if has_custom_hover_name(var1) {
                var19 += var4 / 2;
            }
            set_name(&mut var5, &name);
        }
    }
    let mut var22 = 0;
    for &(var30, var34) in &var7 {
        let mut var37 = weight_cost(var30);
        var22 += 1;
        if var8 {
            var37 = 1.max(var37 / 2);
        }
        var19 += var22 + var34 * var37;
    }
    if var8 {
        var19 = 1.max(var19 / 2);
    }
    st.repair_cost = var19 + var2;
    let mut result = Some(var5);
    if var2 <= 0 {
        result = None;
    }
    if var4 == var2 && var4 > 0 && st.repair_cost >= 40 {
        st.repair_cost = 39;
    }
    if cap && st.repair_cost >= 40 && !creative {
        result = None;
    }
    if let Some(r) = result.as_mut() {
        let mut var26 = repair_cost(r);
        if let Some(var6) = var6 {
            if var26 < repair_cost(var6) {
                var26 = repair_cost(var6);
            }
        }
        if has_custom_hover_name(r) {
            var26 -= 9;
        }
        if var26 < 0 {
            var26 = 0;
        }
        var26 += 2;
        set_repair_cost(r, var26);
        set_enchantments(&var7, r);
    }
    (result, true)
}

/// `AnvilMenu.setItemName(name)`'s edit of the result stack already in the output slot.
pub fn rename_result(result: &mut ItemStack, name: &str) {
    if name.chars().all(java_is_whitespace) {
        reset_hover_name(result);
    } else {
        set_name(result, name);
    }
}
