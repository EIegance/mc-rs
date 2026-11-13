//! `ItemStack.getAttributeModifiers()` and the attribute changes an equipped stack makes: `LivingEntity.onUpdate`'s swap of a
//! slot's stack (`removeModifiers` of the old, `addModifiers` of the new) and `writeCustomNbt`'s removal of the equipment's
//! modifiers. A stack's modifiers are its `AttributeModifiers` tag's list when it has the tag (any attribute name, operations
//! 0 to 2), else the item's defaults (`Item.getDefaultAttributeModifiers`: a tool's or a weapon's attack damage). Each one goes
//! to the attribute instance its name names (`AbstractEntityAttributeContainer.get`: the lower-cased name, then the display
//! name), when the entity has that attribute registered.

use crate::entity::{attribute_value, item_attack_modifier, AttrMod, LivingBase, ModList};
use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound};
use mc_jvm::JString;

/// A `HashMap` / `HashSet` table for `n` entries: 16 buckets, doubled past 3/4 of the table.
fn table(n: usize) -> usize {
    let mut cap = 16usize;
    while n > cap * 3 / 4 {
        cap *= 2;
    }
    cap
}

/// The bucket of a Java hash in a table of `cap` (`HashMap.hash`: the high 16 bits mixed in).
fn bucket(h: i32, cap: usize) -> usize {
    ((h ^ ((h as u32) >> 16) as i32) as usize) & (cap - 1)
}

/// `UUID.hashCode()`, which is the hash of an `AttributeModifier`.
fn uuid_hash(id: (i64, i64)) -> i32 {
    let hilo = id.0 ^ id.1;
    ((hilo >> 32) as i32) ^ (hilo as i32)
}

/// `compound.getLong(key)`: 0 when missing, a crash when another type (the original's `CrashException`).
fn long_of(c: &NbtCompound, k: &str) -> i64 {
    if !c.contains(k) {
        return 0;
    }
    c.get_long(k).unwrap_or_else(|| panic!("{k}: not a long (a CrashException in the original)"))
}

/// `compound.getInt(key)`: 0 when missing.
fn int_of(c: &NbtCompound, k: &str) -> i32 {
    if !c.contains(k) {
        return 0;
    }
    c.get_int(k).unwrap_or_else(|| panic!("{k}: not an int (a CrashException in the original)"))
}

/// `compound.getDouble(key)`: 0.0 when missing.
fn double_of(c: &NbtCompound, k: &str) -> f64 {
    if !c.contains(k) {
        return 0.0;
    }
    match c.get(k) {
        Some(Nbt::Double(v)) => *v,
        _ => panic!("{k}: not a double (a CrashException in the original)"),
    }
}

/// `compound.getString(key)`: "" when missing.
fn string_of(c: &NbtCompound, k: &str) -> JString {
    if !c.contains(k) {
        return JString::new();
    }
    c.get_string(k).cloned().unwrap_or_else(|| panic!("{k}: not a string (a CrashException in the original)"))
}

/// Whether the tags of a stack that the server's code reads - the enchantment lists (`ench`, `StoredEnchantments`) and `AttributeModifiers` - have
/// the shapes that code handles. A stack of another shape (a list that is a string, an entry that is not a compound, an enchantment id that is
/// not one of the ported ones or outside 0..255, a modifier with no name or an operation past 2) throws in the original - a `CrashException` or
/// `ArrayIndexOutOfBoundsException` of the tick, from an item only a creative client can send - and the port panics the same way: the creative slot
/// packet drops such a stack (as it drops one with an unknown id) instead of putting it where the next tick reads it.
pub fn tag_is_safe(stack: &ItemStack) -> bool {
    let Some(tag) = stack.nbt.as_ref() else { return true };
    for key in ["ench", "StoredEnchantments"] {
        if !tag.contains(key) {
            continue;
        }
        let Some(list) = tag.get_list(key) else { return false };
        for el in &list.elements {
            let Nbt::Compound(c) = el else { return false };
            for k in ["id", "lvl"] {
                if !matches!(c.get(k), None | Some(Nbt::Short(_))) {
                    return false;
                }
            }
            let id = match c.get("id") {
                Some(Nbt::Short(v)) => *v as i32,
                _ => 0,
            };
            if !(matches!(id, 0..=7 | 16..=21 | 32..=35 | 48..=51 | 61 | 62) || id == crate::illum::ID) {
                return false;
            }
        }
    }
    if tag.contains("AttributeModifiers") {
        let Some(list) = tag.get_list("AttributeModifiers") else { return false };
        for el in &list.elements {
            let Nbt::Compound(c) = el else { return false };
            let long_ok = |k: &str| !c.contains(k) || c.get_long(k).is_some();
            let (most, least) = (long_ok("UUIDMost"), long_ok("UUIDLeast"));
            let name_ok = c.contains("Name") && c.get_string("Name").is_some_and(|n| !n.units().is_empty());
            let amount_ok = !c.contains("Amount") || matches!(c.get("Amount"), Some(Nbt::Double(_)));
            let op_ok = !c.contains("Operation") || c.get_int("Operation").is_some_and(|o| (0..=2).contains(&o));
            if !(most && least && name_ok && amount_ok && op_ok) {
                return false;
            }
            let zero = |k: &str| c.get_long(k).unwrap_or(0) == 0;
            if !zero("UUIDMost") && !zero("UUIDLeast") && c.contains("AttributeName") && c.get_string("AttributeName").is_none() {
                return false;
            }
        }
    }
    true
}

/// `ItemStack.getAttributeModifiers()`: the (attribute name, modifier) entries of the stack's multimap, in its `entries()` order.
/// With the `AttributeModifiers` tag, `EntityAttributes.fromNbt` of each compound (a name that is empty, or an operation outside
/// 0 to 2, throws in the `AttributeModifier` constructor); a modifier whose UUID has a zero half is not put; the attribute is
/// `AttributeName`. Without the tag, the item's default modifiers.
pub fn stack_modifiers(stack: &ItemStack) -> Vec<(JString, AttrMod)> {
    let mut puts: Vec<(JString, AttrMod)> = Vec::new();
    match stack.nbt.as_ref() {
        Some(tag) if tag.contains("AttributeModifiers") => {
            let list = tag.get_list("AttributeModifiers").unwrap_or_else(|| panic!("AttributeModifiers is not a list (a CrashException in the original)"));
            for el in &list.elements {
                let Nbt::Compound(c) = el else { panic!("an AttributeModifiers entry is not a compound (a ClassCastException in the original)") };
                let id = (long_of(c, "UUIDMost"), long_of(c, "UUIDLeast"));
                let name = string_of(c, "Name");
                let amount = double_of(c, "Amount");
                let operation = int_of(c, "Operation");
                // AttributeModifier's constructor: Validate.notEmpty(name), Validate.inclusiveBetween(0, 2, operation)
                assert!(!name.units().is_empty(), "Modifier name cannot be empty (an IllegalArgumentException in the original)");
                assert!((0..=2).contains(&operation), "Invalid operation (an IllegalArgumentException in the original)");
                if id.0 != 0 && id.1 != 0 {
                    let key = string_of(c, "AttributeName");
                    puts.push((key, AttrMod { name, amount, operation, id }));
                }
            }
        }
        _ => {
            if let Some(m) = item_attack_modifier(stack.id) {
                puts.push((JString::from("generic.attackDamage"), m));
            }
        }
    }
    multimap_order(puts)
}

/// The `HashMultimap` a `puts` sequence makes, in `entries()` order: a value equal to one already under its key (the same
/// UUID) is not put again; the keys come in a `HashMap` order (the buckets of their `hashCode`, ties in the put order), each
/// key's values in a `HashSet` order (the buckets of their UUIDs, ties in the put order).
fn multimap_order(puts: Vec<(JString, AttrMod)>) -> Vec<(JString, AttrMod)> {
    let mut kept: Vec<(JString, AttrMod)> = Vec::new();
    for (k, m) in puts {
        if !kept.iter().any(|(kk, mm)| *kk == k && mm.id == m.id) {
            kept.push((k, m));
        }
    }
    let mut keys: Vec<JString> = Vec::new();
    for (k, _) in &kept {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    let kcap = table(keys.len());
    keys.sort_by_key(|k| bucket(k.hash_code(), kcap));
    let mut out = Vec::with_capacity(kept.len());
    for k in keys {
        let mut vals: Vec<AttrMod> = kept.iter().filter(|(kk, _)| *kk == k).map(|(_, m)| m.clone()).collect();
        let vcap = table(vals.len());
        vals.sort_by_key(|m| bucket(uuid_hash(m.id), vcap));
        out.extend(vals.into_iter().map(|m| (k.clone(), m)));
    }
    out
}

/// The attributes an entity has registered (its constructors' `getAttributes().register(...)`): `follow` (a mob's follow range),
/// `attack` (a player's, or a monster's), `reinforce` (a zombie's), `horse` (a horse's jump strength).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registered {
    pub follow: bool,
    pub attack: bool,
    pub reinforce: bool,
    pub horse: bool,
}

impl Registered {
    /// A player: `LivingEntity`'s three and `PlayerEntity`'s attack damage.
    pub const PLAYER: Registered = Registered { follow: false, attack: true, reinforce: false, horse: false };

    /// A mob: `MobEntity`'s follow range, the attack damage of a monster (`attack_damage`), a zombie's reinforcements, a horse's jump.
    pub fn mob(l: &LivingBase, zombie: bool) -> Registered {
        Registered { follow: true, attack: l.attack_damage.is_some(), reinforce: zombie, horse: l.horse.is_some() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    MaxHealth,
    Knockback,
    Speed,
    Follow,
    Attack,
    Reinforce,
    JumpStrength,
}

/// `AbstractEntityAttributeContainer.get(name)`: the attribute a modifier's name names, among the registered ones.
fn slot_of(name: &JString, reg: Registered) -> Option<Slot> {
    let slot = match name.to_string_lossy().to_lowercase().as_str() {
        "generic.maxhealth" | "max health" => Slot::MaxHealth,
        "generic.knockbackresistance" | "knockback resistance" => Slot::Knockback,
        "generic.movementspeed" | "movement speed" => Slot::Speed,
        "generic.followrange" | "follow range" => Slot::Follow,
        "generic.attackdamage" => Slot::Attack,
        "zombie.spawnreinforcements" => Slot::Reinforce,
        "horse.jumpstrength" => Slot::JumpStrength,
        _ => return None,
    };
    let has = match slot {
        Slot::Follow => reg.follow,
        Slot::Attack => reg.attack,
        Slot::Reinforce => reg.reinforce,
        Slot::JumpStrength => reg.horse,
        Slot::MaxHealth | Slot::Knockback | Slot::Speed => true,
    };
    has.then_some(slot)
}

/// `ModifiableEntityAttributeInstance.removeModifier` (`add` false), and `addModifier` after it (`add` true, as
/// `AbstractEntityAttributeContainer.addModifiers` does): the modifier with the UUID goes, the new one comes last.
fn put(list: &mut ModList, m: &AttrMod, add: bool) {
    list.retain(|x| x.id != m.id);
    if add {
        list.push(m.clone());
    }
}

/// `removeModifiers` (`add` false) or `addModifiers` (`add` true) of `entries` on a living entity's attributes. A player's
/// attack damage modifiers are `attack` (the player keeps them outside its `LivingBase`); a mob's are `l.attack_mods`. A change
/// of a tracked attribute (the maximum health, the movement speed) sets its dirty flag, as `markDirty` does, whether or not the
/// modifier was there. The maximum health is recomputed from its base (`getBase`), the knockback resistance clamped to 0 .. 1.
pub fn apply_entries(l: &mut LivingBase, attack: Option<&mut ModList>, reg: Registered, entries: &[(JString, AttrMod)], add: bool) {
    let mut attack = attack;
    for (name, m) in entries {
        let Some(slot) = slot_of(name, reg) else { continue };
        match slot {
            Slot::MaxHealth => {
                put(&mut l.health_mods, m, add);
                let base = *l.health_base.get_or_insert(l.max_health as f64);
                l.max_health = attribute_value(base, &l.health_mods) as f32;
                l.max_health_dirty = true;
            }
            Slot::Knockback => {
                put(&mut l.kb_mods, m, add);
                // RangedEntityAttribute(0.0, 0.0, 1.0)
                l.kb_resist = attribute_value(l.kb_base, &l.kb_mods).min(1.0);
            }
            Slot::Speed => {
                put(&mut l.speed_mods, m, add);
                l.speed_dirty = true;
            }
            Slot::Follow => put(&mut l.follow_mods, m, add),
            Slot::Attack => match attack.as_deref_mut() {
                Some(list) => put(list, m, add),
                None => put(&mut l.attack_mods, m, add),
            },
            Slot::Reinforce => put(&mut l.reinforce_mods, m, add),
            Slot::JumpStrength => panic!("a horse's jumpStrength modifier is not ported"),
        }
    }
}

/// `LivingEntity.onUpdate`'s swap of one equipment slot whose stack changed: `removeModifiers` of the stack it had (when it had
/// one), then `addModifiers` of the new one (when there is one).
pub fn swap_equipment(l: &mut LivingBase, attack: Option<&mut ModList>, reg: Registered, prev: Option<&ItemStack>, cur: Option<&ItemStack>) {
    let mut attack = attack;
    if let Some(p) = prev {
        apply_entries(l, attack.as_deref_mut(), reg, &stack_modifiers(p), false);
    }
    if let Some(c) = cur {
        apply_entries(l, attack, reg, &stack_modifiers(c), true);
    }
}
