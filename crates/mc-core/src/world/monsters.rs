//! Natural monster spawning's pieces (D133), bug-for-bug: the biomes' monster entries, `World.getLocalDifficulty`, the
//! monsters' `canSpawn` (`MonsterEntity.canSpawnAtLightLevel`, `SlimeEntity.canSpawn`), `EnchantmentHelper.
//! addRandomEnchantment` for the equipment a mob is given, and each kind's `initialize` (`MobEntity` follow-range bonus,
//! zombie and skeleton equipment, the spider's potion effect and jockey).
#![allow(clippy::manual_clamp, clippy::neg_cmp_op_on_partial_ord)]

use super::*;
use crate::entity::{AttrMod, Entity, MobKind, PathMob};
use crate::item::ItemStack;
use crate::math_helper::floor_d;
use crate::nbt::{Nbt, NbtCompound, NbtList};

/// `Biome.getSpawnEntries(MONSTER)`: name, weight, minimum and maximum group size. The default list; swamps add a
/// second (rare) slime entry, jungles an ocelot; mushroom islands clear it; the nether and the end have their own.
pub(super) fn monster_entries(biome: i32) -> Vec<(&'static str, i32, i32, i32)> {
    let mut v = vec![("Spider", 10, 4, 4), ("Zombie", 10, 4, 4), ("Skeleton", 10, 4, 4), ("Creeper", 10, 4, 4), ("Slime", 10, 4, 4), ("Enderman", 1, 1, 4)];
    match biome {
        14 | 15 => v.clear(),
        6 => v.push(("Slime", 1, 1, 1)),
        21 | 22 => v.push(("Ocelot", 2, 1, 1)),
        8 => panic!("natural spawning in the nether is not ported"),
        9 => panic!("natural spawning in the end is not ported"),
        _ => {}
    }
    v
}

/// `BABY_SPEED_ID` = B9766B59-9566-4402-BC1F-2EE2A276D836 (most, least significant bits).
const BABY_SPEED_ID: (i64, i64) = (0xB976_6B59_9566_4402_u64 as i64, 0xBC1F_2EE2_A276_D836_u64 as i64);

/// The data a spawn group passes from one mob's `initialize` to the next (`EntityData`).
#[derive(Clone, Copy, Debug)]
pub(super) enum SpawnData {
    Zombie { baby: bool, villager: bool },
    Spider { effect: i32 },
}

/// `ArmorItem` ids by `getEquipmentForSlot(slot, level)`: level 0 leather, 1 gold, 2 chain, 3 iron, 4 diamond.
fn equipment_for_slot(slot: usize, level: i32) -> Option<i32> {
    const HELMET: [i32; 5] = [298, 314, 302, 306, 310];
    if !(0..=4).contains(&level) {
        return None;
    }
    // slot 4 helmet .. 1 boots; the item ids of a tier's pieces follow each other (helmet, chestplate, leggings, boots)
    let piece = 4 - slot;
    Some(HELMET[level as usize] + piece as i32)
}

/// `MobEntity.getEquipmentSlot(stack)`: 4 a pumpkin, a skull or a helmet, 3 a chestplate, 2 leggings, 1 boots, else 0.
fn equipment_slot(id: i32) -> usize {
    match id {
        86 | 397 => 4,
        298..=317 => 4 - ((id - 298) % 4) as usize,
        _ => 0,
    }
}

/// `SwordItem.getAttackDamage()` (4 plus the tier's bonus).
fn sword_damage(id: i32) -> Option<f32> {
    match id {
        268 | 283 => Some(4.0),
        272 => Some(5.0),
        267 => Some(6.0),
        276 => Some(7.0),
        _ => None,
    }
}

/// `ArmorItem.protection` (the tier's damage reduction of the piece).
fn armor_protection(id: i32) -> Option<i32> {
    if !(298..=317).contains(&id) {
        return None;
    }
    const TIERS: [[i32; 4]; 5] = [[1, 3, 2, 1], [2, 5, 4, 1], [2, 6, 5, 2], [3, 8, 6, 3], [2, 5, 3, 1]];
    Some(TIERS[((id - 298) / 4) as usize][((id - 298) % 4) as usize])
}

/// `Item.getEnchantability()` of the equipment a mob can have.
fn enchantability(id: i32) -> i32 {
    match id {
        261 => 1,
        298..=301 => 15,
        302..=305 => 12,
        306..=309 => 9,
        310..=313 => 10,
        314..=317 => 25,
        256 | 267 => 14,
        other => panic!("the enchantability of item {other} is not ported"),
    }
}

/// `EnchantmentCategory`: 0 all, 1 armor, 2 feet, 3 legs, 4 torso, 5 head, 6 weapon, 7 digger, 8 bow.
fn category_can_enchant(category: i32, item: i32) -> bool {
    if category == 0 {
        return true;
    }
    match item {
        298..=317 => {
            if category == 1 {
                return true;
            }
            match (item - 298) % 4 {
                0 => category == 5,
                1 => category == 4,
                2 => category == 3,
                _ => category == 2,
            }
        }
        267 => category == 6,
        256 => category == 7,
        261 => category == 8,
        other => panic!("the enchantment category of item {other} is not ported"),
    }
}

/// An `Enchantment`: id, weight, category, the levels' minimum / maximum xp requirement, its max level.
struct Ench {
    weight: i32,
    category: i32,
}

fn ench(id: i32) -> Ench {
    let (weight, category) = match id {
        0 => (10, 1),
        1 => (5, 1),
        2 => (5, 2),
        3 => (2, 1),
        4 => (5, 1),
        5 => (2, 5),
        6 => (2, 5),
        7 => (1, 4),
        16 => (10, 6),
        17 => (5, 6),
        18 => (5, 6),
        19 => (5, 6),
        20 => (2, 6),
        21 => (2, 6),
        32 => (10, 7),
        33 => (1, 7),
        34 => (5, 7),
        35 => (2, 7),
        48 => (10, 8),
        49 => (2, 8),
        50 => (2, 8),
        51 => (1, 8),
        _ => unreachable!(),
    };
    Ench { weight, category }
}

const ENCH_IDS: [i32; 22] = [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 32, 33, 34, 35, 48, 49, 50, 51];

/// `getMaxLevel()`.
fn max_level(id: i32) -> i32 {
    match id {
        0..=4 => 4,
        5 => 3,
        6 => 1,
        7 => 3,
        16..=18 => 5,
        19 | 20 => 2,
        21 => 3,
        32 => 5,
        33 => 1,
        34 => 3,
        35 => 3,
        48 => 5,
        49 => 2,
        50 | 51 => 1,
        _ => unreachable!(),
    }
}

/// `getMinXpRequirement(level)`.
fn min_xp(id: i32, level: i32) -> i32 {
    match id {
        0..=4 => {
            const MIN: [i32; 5] = [1, 10, 5, 5, 3];
            const MOD: [i32; 5] = [11, 8, 6, 8, 6];
            MIN[id as usize] + (level - 1) * MOD[id as usize]
        }
        5 => 10 * level,
        6 => 1,
        7 => 10 + 20 * (level - 1),
        16..=18 => {
            const MIN: [i32; 3] = [1, 5, 5];
            const MOD: [i32; 3] = [11, 8, 8];
            let t = (id - 16) as usize;
            MIN[t] + (level - 1) * MOD[t]
        }
        19 => 5 + 20 * (level - 1),
        20 => 10 + 20 * (level - 1),
        21 | 35 => 15 + (level - 1) * 9,
        32 => 1 + (level - 1) * 10,
        33 => 15,
        34 => 5 + (level - 1) * 8,
        48 => 1 + (level - 1) * 10,
        49 => 12 + (level - 1) * 20,
        50 | 51 => 20,
        _ => unreachable!(),
    }
}

/// `getMaxXpRequirement(level)`.
fn max_xp(id: i32, level: i32) -> i32 {
    match id {
        0..=4 => {
            const MAX: [i32; 5] = [20, 12, 10, 12, 15];
            min_xp(id, level) + MAX[id as usize]
        }
        5 => min_xp(id, level) + 30,
        6 => min_xp(id, level) + 40,
        7 => min_xp(id, level) + 50,
        16..=18 => min_xp(id, level) + 20,
        // Knockback, fire aspect, looting, unbreaking: `super.getMinXpRequirement(level)` = 1 + level * 10, plus 50
        19..=21 | 34 | 35 => 1 + level * 10 + 50,
        32 => min_xp(id, level) + 50,
        33 => 1 + level * 10 + 50,
        48 => min_xp(id, level) + 15,
        49 => min_xp(id, level) + 25,
        50 | 51 => 50,
        _ => unreachable!(),
    }
}

/// `chosen.isCompatible(other)` (`chosen` is the enchantment already picked).
fn compatible(chosen: i32, other: i32) -> bool {
    let protection = |i: i32| (0..=4).contains(&i);
    let damage = |i: i32| (16..=18).contains(&i);
    if protection(chosen) {
        if protection(other) {
            // ProtectionEnchantment.isCompatible: the same type is out, else only feather falling mixes
            return chosen != other && (chosen == 2 || other == 2);
        }
        return chosen != other;
    }
    if damage(chosen) {
        return !damage(other);
    }
    if chosen == 21 || chosen == 35 {
        return chosen != other && other != 33;
    }
    if chosen == 33 {
        return chosen != other && other != 35;
    }
    chosen != other
}

/// `ItemStack.matches`' tag test: `this.nbt == null && other.nbt != null ? false : this.nbt == null || this.nbt.equals(other.nbt)`.
pub(super) fn nbt_matches(this: Option<&NbtCompound>, other: Option<&NbtCompound>) -> bool {
    match (this, other) {
        (None, None) => true,
        (None, Some(_)) => false,
        (Some(a), Some(b)) => nbt_eq(a, b),
        (Some(_), None) => false,
    }
}

/// `NbtCompound.equals`: the same tags, equal.
fn nbt_eq(a: &NbtCompound, b: &NbtCompound) -> bool {
    a.name == b.name && a.len() == b.len() && a.iter().all(|(k, v)| b.get_j(k).is_some_and(|w| nbt_value_eq(v, w)))
}

fn nbt_value_eq(a: &Nbt, b: &Nbt) -> bool {
    match (a, b) {
        (Nbt::End, Nbt::End) => true,
        (Nbt::Byte(x), Nbt::Byte(y)) => x == y,
        (Nbt::Short(x), Nbt::Short(y)) => x == y,
        (Nbt::Int(x), Nbt::Int(y)) => x == y,
        (Nbt::Long(x), Nbt::Long(y)) => x == y,
        (Nbt::Float(x), Nbt::Float(y)) => x.to_bits() == y.to_bits(),
        (Nbt::Double(x), Nbt::Double(y)) => x.to_bits() == y.to_bits(),
        (Nbt::ByteArray(x), Nbt::ByteArray(y)) => x == y,
        (Nbt::String(x), Nbt::String(y)) => x == y,
        (Nbt::IntArray(x), Nbt::IntArray(y)) => x == y,
        (Nbt::List(x), Nbt::List(y)) => x.elements.len() == y.elements.len() && x.elements.iter().zip(&y.elements).all(|(p, q)| nbt_value_eq(p, q)),
        (Nbt::Compound(x), Nbt::Compound(y)) => nbt_eq(x, y),
        _ => false,
    }
}

/// `EnchantmentHelper.addRandomEnchantment(random, item, xpLevel)` (not a book). The available entries are a
/// `HashMap<Integer, EnchantmentEntry>` keyed by the enchantment id: with at most eight entries of ids that are
/// distinct mod 16 its iteration order is by id.
pub(super) fn add_random_enchantment(random: &mc_jvm::JavaRandom, stack: &mut ItemStack, xp_level: i32) {
    let ability = enchantability(stack.id);
    if ability <= 0 {
        return;
    }
    let mut v = ability / 2;
    v = 1 + random.next_int_bounded((v >> 1) + 1) + random.next_int_bounded((v >> 1) + 1);
    let level = v + xp_level;
    let f = (random.next_float() + random.next_float() - 1.0f32) * 0.15f32;
    let mut xp = (level as f32 * (1.0f32 + f) + 0.5f32) as i32;
    if xp < 1 {
        xp = 1;
    }
    // getAvailableEnchantmentEntries: later levels overwrite earlier ones of the same enchantment
    let mut map: Vec<(i32, i32)> = Vec::new();
    for id in ENCH_IDS {
        if !category_can_enchant(ench(id).category, stack.id) {
            continue;
        }
        for l in 1..=max_level(id) {
            if xp >= min_xp(id, l) && xp <= max_xp(id, l) {
                match map.iter_mut().find(|e| e.0 == id) {
                    Some(e) => e.1 = l,
                    None => map.push((id, l)),
                }
            }
        }
    }
    if map.is_empty() {
        return;
    }
    let pick = |map: &[(i32, i32)]| -> (i32, i32) {
        let total: i32 = map.iter().map(|e| ench(e.0).weight).sum();
        let mut r = random.next_int_bounded(total);
        for e in map {
            r -= ench(e.0).weight;
            if r < 0 {
                return *e;
            }
        }
        unreachable!("a picked enchantment")
    };
    let first = pick(&map);
    let mut chosen = vec![first];
    let mut x = xp;
    while random.next_int_bounded(50) <= x {
        map.retain(|e| chosen.iter().all(|c| compatible(c.0, e.0)));
        if !map.is_empty() {
            chosen.push(pick(&map));
        }
        x >>= 1;
    }
    for (id, lvl) in chosen {
        add_enchantment(stack, id, lvl);
    }
}

/// The `ench` entries of a stack as (id, level), in list order (`ItemStack.getEnchantments`; `getShort` of a missing key
/// is 0).
fn ench_entries(stack: Option<&ItemStack>) -> Vec<(i32, i32)> {
    let Some(Nbt::List(l)) = stack.and_then(|s| s.nbt.as_ref()).and_then(|t| t.get("ench")) else { return Vec::new() };
    l.elements
        .iter()
        .map(|e| {
            let Nbt::Compound(c) = e else { panic!("an enchantment entry that is not a compound is not ported") };
            let short = |k: &str| match c.get(k) {
                Some(Nbt::Short(v)) => *v as i32,
                None => 0,
                _ => panic!("an enchantment tag of another type is not ported"),
            };
            (short("id"), short("lvl"))
        })
        .collect()
}

/// `EnchantmentHelper.getLevel(id, stack)`: the first entry with the id.
pub(super) fn ench_level(stack: Option<&ItemStack>, id: i32) -> i32 {
    ench_entries(stack).into_iter().find(|e| e.0 == id).map_or(0, |e| e.1)
}

/// `EnchantmentHelper.modifyDamage(attacker, target)` for the attacker's held stack: sharpness (16) `level * 1.25F`,
/// smite (17) and bane of arthropods (18) `level * 2.5F` against the undead / arthropods, summed in the list's order.
/// `mob_type`: 1 undead, 2 arthropod, 0 anything else.
pub(super) fn ench_extra_damage(stack: Option<&ItemStack>, mob_type: i32) -> f32 {
    let mut damage = 0.0f32;
    for (id, level) in ench_entries(stack) {
        let extra = match id {
            16 => level as f32 * 1.25f32,
            17 if mob_type == 1 => level as f32 * 2.5f32,
            18 if mob_type == 2 => level as f32 * 2.5f32,
            _ => 0.0f32,
        };
        damage += extra;
    }
    damage
}

/// `LivingEntity.getMobType()` as [`ench_extra_damage`] takes it.
pub(super) fn mob_type_of(kind: Option<MobKind>) -> i32 {
    match kind {
        Some(MobKind::Zombie | MobKind::Skeleton) => 1,
        Some(MobKind::Spider) => 2,
        _ => 0,
    }
}

impl World {
    /// `ItemStack.addEnchantment(Enchantment.BY_ID[id], level)` (the probes' hand-made stacks).
    pub fn item_nbt_matches(a: Option<&NbtCompound>, b: Option<&NbtCompound>) -> bool {
        nbt_matches(a, b)
    }

    pub fn item_add_enchantment(stack: &mut ItemStack, id: i32, level: i32) {
        add_enchantment(stack, id, level);
    }
}

/// `ItemStack.addEnchantment(enchantment, level)`: `{id: short, lvl: short (the level as a byte)}` in the `ench` list.
fn add_enchantment(stack: &mut ItemStack, id: i32, level: i32) {
    let tag = stack.nbt.get_or_insert_with(NbtCompound::new);
    if !tag.contains("ench") {
        tag.put("ench", Nbt::List(NbtList::new()));
    }
    let mut list = match tag.get("ench") {
        Some(Nbt::List(l)) => l.clone(),
        _ => unreachable!(),
    };
    let mut c = NbtCompound::new();
    c.put("id", Nbt::Short(id as i16));
    c.put("lvl", Nbt::Short((level as i8) as i16));
    list.add(Nbt::Compound(c));
    tag.put("ench", Nbt::List(list));
}

impl World {
    /// A jungle's "monster" ocelot (`JungleBiome` adds it to the monster entries): constructed (its three
    /// `Math.random()` draws, an id and a Random seed spent), placed with a yaw, `OcelotEntity.canSpawn` - a third of the
    /// time no, else free space on grass or leaves from sea level up. One that can spawn is not ported.
    pub(super) fn natural_spawn_ocelot(&mut self, x: f64, y: f64, z: f64) -> bool {
        for _ in 0..3 {
            let _ = self.math_random.next_double();
        }
        let _yaw = self.random.next_float() * 360.0f32;
        let mut b = crate::entity::EntityBase::new();
        b.set_size(0.6, 0.8);
        b.set_position(x, y, z);
        self.next_network_id += 1;
        self.entity_randoms += 1;
        if self.random.next_int_bounded(3) == 0 {
            return false;
        }
        if self.is_unobstructed_pub(&b.shape) && self.get_collisions(&b.shape).is_empty() && !self.contains_liquid_pub(&b.shape) {
            let (bx, by, bz) = (floor_d(b.x), floor_d(b.shape.min_y), floor_d(b.z));
            if by < 63 {
                return false;
            }
            let below = self.get_block(bx, by - 1, bz);
            if below == 2 || below == 18 {
                panic!("an ocelot spawning is not ported");
            }
        }
        false
    }

    /// `MobEntity.mobTick`'s looting (after `LivingEntity.mobTick`): a mob that `canPickupLoot` takes the items within one
    /// block sideways whose slot (`getEquipmentSlot`: armour by its piece, a pumpkin on the head, anything else the hand)
    /// is empty or holds a worse one (a better sword or armour; else nothing), drops what it held on a roll, keeps the
    /// pickup as `persistent`, with a drop chance of 2.
    pub(super) fn mob_loot_pickup(&mut self, e: &mut crate::entity::EntityBase, l: &mut crate::entity::LivingBase) {
        if !l.pickup_loot || l.dead || !self.mob_griefing {
            return;
        }
        let b = e.shape.grown(1.0, 0.0, 1.0);
        for id in self.entities_in_box(None, &b) {
            let (nid, stack) = match self.entity_map.get(&id) {
                Some(Entity::Item(it)) if !it.base.removed => (it.base.network_id, it.stack.clone()),
                _ => continue,
            };
            let slot = equipment_slot(stack.id);
            let mut take = true;
            if let Some(old) = l.equipment[slot].as_ref() {
                take = if slot == 0 {
                    match (sword_damage(stack.id), sword_damage(old.id)) {
                        (Some(_), None) => true,
                        (Some(a), Some(b)) => {
                            if a == b {
                                stack.metadata > old.metadata || stack.nbt.is_some() && old.nbt.is_none()
                            } else {
                                a > b
                            }
                        }
                        _ => false,
                    }
                } else {
                    match (armor_protection(stack.id), armor_protection(old.id)) {
                        (Some(_), None) => true,
                        (Some(a), Some(b)) => {
                            if a == b {
                                stack.metadata > old.metadata || stack.nbt.is_some() && old.nbt.is_none()
                            } else {
                                a > b
                            }
                        }
                        _ => false,
                    }
                };
            }
            if take {
                if let Some(old) = l.equipment[slot].clone() {
                    if l.random.next_float() - 0.1f32 < l.drop_chances[slot] {
                        self.entity_drop_stack(e, old, 0.0);
                    }
                }
                l.equipment[slot] = Some(stack);
                l.drop_chances[slot] = 2.0;
                l.persistent = true;
                // sendPickup(item, 1): the item's trackers are told who took it
                let _ = nid;
                self.entity_notify(EntityEvent::Pickup { item: nid, player: e.id, count: 1 });
                if let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) {
                    it.base.removed = true;
                }
            }
        }
    }

    /// `SlimeEntity.setSize(size)`: synced data 16, the box, the maximum health (size squared) and full health, the
    /// experience.
    pub fn slime_set_size(m: &mut PathMob, size: i32) {
        m.slime.size = size;
        m.base.set_size(0.6f32 * size as f32, 0.6f32 * size as f32);
        let (x, y, z) = (m.base.x, m.base.y, m.base.z);
        m.base.set_position(x, y, z);
        m.living.max_health = (size * size) as f32;
        m.living.health = m.living.max_health;
        m.living.xp_drop = size;
        m.living.loot = crate::entity::Loot::Slime { size };
        Self::slime_sounds(&mut m.living, size);
    }

    /// The slime's hurt and death sound (`mob.slime.big` above size 1) and `getSoundVolume()` (0.4 x size).
    pub(super) fn slime_sounds(l: &mut crate::entity::LivingBase, size: i32) {
        let name = if size > 1 { "mob.slime.big" } else { "mob.slime.small" };
        l.hurt_sound = Some(name);
        l.death_sound = Some(name);
        l.sound_volume = 0.4f32 * size as f32;
    }

    /// `SlimeEntity.remove()` of a dead big slime: `2 + nextInt(3)` new slimes of half the size, placed around it at
    /// half a block above (`(i % 2 - 0.5F) * size / 4` and `(i / 2 - 0.5F) * size / 4` sideways), a yaw from its Random.
    pub(super) fn slime_split(&mut self, e: &crate::entity::EntityBase, l: &mut crate::entity::LivingBase, size: i32) {
        let count = 2 + l.random.next_int_bounded(3);
        for i in 0..count {
            let dx = (i % 2) as f32 - 0.5f32;
            let dz = (i / 2) as f32 - 0.5f32;
            let dx = (dx * size as f32 / 4.0f32) as f64;
            let dz = (dz * size as f32 / 4.0f32) as f64;
            let mut child = self.new_slime(0.0, 0.0, 0.0);
            Self::slime_set_size(&mut child, size / 2);
            let yaw = l.random.next_float() * 360.0f32;
            Self::set_position_and_angles(&mut child.base, &mut child.living, e.x + dx, e.y + 0.5, e.z + dz, yaw, 0.0);
            self.add_entity(Entity::PathMob(child));
        }
    }

    /// `SlimeEntity.onPlayerCollision(player)`: a big slime that sees the player within 0.6 x its size hurts it by its size
    /// (a mob source), and plays the attack sound with a pitch from its Random.
    pub(super) fn slime_on_player_collision(&mut self, id: u64, p: &mut crate::entity::PlayerEntity) {
        let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { return };
        let size = m.slime.size;
        if size <= 1 {
            return;
        }
        let (base, eye) = (m.base.clone(), m.living.eye_height(&m.base));
        let from = (base.x, base.y + eye as f64, base.z);
        let to = (p.base.x, p.base.y + 1.62f32 as f64, p.base.z);
        if self.ray_trace(from, to).is_some() {
            return;
        }
        let (dx, dy, dz) = (base.x - p.base.x, base.y - p.base.y, base.z - p.base.z);
        let reach = 0.6 * size as f64;
        if !(dx * dx + dy * dy + dz * dz < reach * reach) {
            return;
        }
        if self.player_take_damage(p, super::mining::PlayerDamage::Mob { id: base.id, x: base.x, z: base.z }, size as f32) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { return };
            let pitch = (m.living.random.next_float() - m.living.random.next_float()) * 0.2f32 + 1.0f32;
            self.living_sound(&base, "mob.attack", 1.0, pitch);
        }
    }

    /// `TempleStructure.isWitchHut(x, y, z)`: the first temple start whose bounds hold the column and one of whose pieces
    /// holds the position, and whose first piece is a witch hut.
    pub(super) fn is_witch_hut(&self, x: i32, y: i32, z: i32) -> bool {
        use crate::structure::{temple, Piece, StartKind};
        let Some(src) = self.source.as_ref() else { return false };
        let Some(feature) = src.structures.iter().flatten().find(|f| f.kind == StartKind::Temple) else { return false };
        for i in feature.in_map_order() {
            let s = &feature.starts[i];
            if s.is_valid() && s.bounds.intersects_xz(x, z, x, z) && s.pieces.iter().any(|p| p.base().bounds.contains(x, y, z)) {
                return matches!(s.pieces.first(), Some(Piece::Temple(t)) if t.kind == temple::Kind::WitchHut);
            }
        }
        false
    }

    /// `new SlimeEntity(world)` at a position.
    pub fn new_slime(&mut self, x: f64, y: f64, z: f64) -> PathMob {
        self.new_animal(MobKind::Slime, x, y, z)
    }

    /// `new EndermanEntity(world)` at a position.
    pub fn new_enderman(&mut self, x: f64, y: f64, z: f64) -> PathMob {
        self.new_animal(MobKind::Enderman, x, y, z)
    }

    /// `getGeneratorType() == FLAT` (no flat generator is modelled).
    fn is_flat_world(&self) -> bool {
        false
    }

    /// `World.getSeed()`.
    fn world_seed(&self) -> i64 {
        self.source.as_ref().expect("a chunk source").seed
    }

    /// What a save leaves behind in the live stacks: `ItemStack.writeNbt` puts the stack's tag under "tag", which renames
    /// it. Every saved entity's equipment and every saved item entity's stack (the entities of the loaded chunks) have
    /// their tags renamed, so the equipment sync of the next tick sees a difference and sends the stacks again.
    pub fn touch_saved_tags(&mut self) {
        let keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        for (cx, cz) in keys {
            let ids: Vec<u64> = match self.entity_sections.get(&(cx, cz)) {
                Some(s) => s.iter().flat_map(|l| l.iter().copied()).collect(),
                None => continue,
            };
            for id in ids {
                let rename = |st: &mut Option<ItemStack>| {
                    if let Some(n) = st.as_mut().and_then(|s| s.nbt.as_mut()) {
                        n.name = mc_jvm::JString::from("tag");
                    }
                };
                match self.entity_map.get_mut(&id) {
                    Some(Entity::PathMob(m)) if !m.base.removed => {
                        for s in m.living.equipment.iter_mut() {
                            rename(s);
                        }
                    }
                    Some(Entity::Item(it)) if !it.base.removed => {
                        if let Some(n) = it.stack.nbt.as_mut() {
                            n.name = mc_jvm::JString::from("tag");
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `World.getMoonSize()`.
    pub(super) fn moon_size(&self) -> f32 {
        const MOON: [f32; 8] = [1.0, 0.75, 0.5, 0.25, 0.0, 0.25, 0.5, 0.75];
        MOON[((self.day_time / 24000) % 8) as usize]
    }

    /// `World.getLocalDifficulty(x, y, z)`.
    pub(super) fn local_difficulty(&mut self, x: i32, y: i32, z: i32) -> f32 {
        let mut d = 0.0f32;
        let hard = self.difficulty == 3;
        let _ = y;
        if self.is_chunk_loaded_at(x >> 4, z >> 4) {
            let moon = self.moon_size();
            let inhabited = self.loaded(x >> 4, z >> 4).inhabited_time;
            let t = inhabited as f32 / 3600000.0f32;
            let t = if t < 0.0 {
                0.0
            } else if t > 1.0 {
                1.0
            } else {
                t
            };
            d += t * if hard { 1.0f32 } else { 0.75f32 };
            d += moon * 0.25f32;
        }
        if self.difficulty < 2 {
            d *= self.difficulty as f32 / 2.0f32;
        }
        let max = if hard { 1.5f32 } else { 1.0f32 };
        if d < 0.0 {
            0.0
        } else if d > max {
            max
        } else {
            d
        }
    }

    /// `MonsterEntity.canSpawnAtLightLevel()` (the mob's own Random: the sky light against `nextInt(32)`, then the
    /// brightness - at the thunderstorm's darkness - against `nextInt(8)`).
    pub(super) fn monster_light_ok(&mut self, b: &crate::entity::EntityBase, l: &crate::entity::LivingBase) -> bool {
        let (x, y, z) = (floor_d(b.x), floor_d(b.shape.min_y), floor_d(b.z));
        if self.get_light(LightType::Sky, x, y, z) > l.random.next_int_bounded(32) {
            return false;
        }
        let mut level = self.get_raw_brightness(x, y, z);
        if self.is_thundering() {
            let old = self.ambient_darkness;
            self.ambient_darkness = 10;
            level = self.get_raw_brightness(x, y, z);
            self.ambient_darkness = old;
        }
        level <= l.random.next_int_bounded(8)
    }

    /// `SlimeEntity.canSpawn()`.
    pub(super) fn slime_can_spawn(&mut self, m: &mut PathMob) -> bool {
        let (x, y, z) = (floor_d(m.base.x), m.base.y, floor_d(m.base.z));
        if self.is_flat_world() && m.living.random.next_int_bounded(4) != 1 {
            return false;
        }
        if m.slime.size == 1 || self.difficulty > 0 {
            let biome = self.get_biome(x, z).id;
            if biome == 6
                && y > 50.0
                && y < 70.0
                && m.living.random.next_float() < 0.5f32
                && m.living.random.next_float() < self.moon_size()
                && self.get_raw_brightness(x, floor_d(m.base.y), z) <= m.living.random.next_int_bounded(8)
            {
                return self.mob_entity_can_spawn_pub(&m.base);
            }
            if m.living.random.next_int_bounded(10) == 0 && self.slime_chunk(x >> 4, z >> 4) && y < 40.0 {
                return self.mob_entity_can_spawn_pub(&m.base);
            }
        }
        false
    }

    /// `chunk.getRandomForSlime(987234911L).nextInt(10) == 0`.
    fn slime_chunk(&self, cx: i32, cz: i32) -> bool {
        let s = self.world_seed();
        let a = cx.wrapping_mul(cx).wrapping_mul(4987142);
        let b = cx.wrapping_mul(5947611);
        let c = (cz.wrapping_mul(cz) as i64).wrapping_mul(4392871);
        let d = cz.wrapping_mul(389711);
        let seed = s.wrapping_add(a as i64).wrapping_add(b as i64).wrapping_add(c).wrapping_add(d as i64) ^ 987234911i64;
        mc_jvm::JavaRandom::new(seed).next_int_bounded(10) == 0
    }

    /// `MobEntity.initialize` for a monster kind (the others use [`World::natural_spawn_one`]'s own): `followRange`'s
    /// "Random spawn bonus" (operation 1) from the mob's Random.
    pub(super) fn mob_initialize(m: &mut PathMob) {
        let g = m.living.random.next_gaussian();
        Self::add_follow_modifier(m, "Random spawn bonus", g * 0.05, 1);
    }

    /// `followRange.addModifier(...)` and the value the navigation reads (`computeValue`, clamped to 0 .. 2048).
    pub(super) fn add_follow_modifier(m: &mut PathMob, name: &str, amount: f64, operation: i32) {
        m.living.follow_mods.push(AttrMod { name: mc_jvm::JString::from(name), amount, operation, id: (0, 0) });
        let base = m.living.follow_base;
        let mut v = base;
        for md in m.living.follow_mods.iter().filter(|x| x.operation == 0) {
            v += md.amount;
        }
        let v1 = v;
        for md in m.living.follow_mods.iter().filter(|x| x.operation == 1) {
            v += v1 * md.amount;
        }
        for md in m.living.follow_mods.iter().filter(|x| x.operation == 2) {
            v *= 1.0 + md.amount;
        }
        m.nav.follow_range = v.clamp(0.0, 2048.0);
    }

    /// `MobEntity.addRandomEquipment()`'s armour (a zombie or skeleton).
    fn mob_add_random_equipment(&mut self, m: &mut PathMob) {
        let diff = self.local_difficulty(floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
        let r = &m.living.random;
        if r.next_float() < 0.15f32 * diff {
            let mut level = r.next_int_bounded(2);
            let chance = if self.difficulty == 3 { 0.1f32 } else { 0.25f32 };
            if r.next_float() < 0.095f32 {
                level += 1;
            }
            if r.next_float() < 0.095f32 {
                level += 1;
            }
            if r.next_float() < 0.095f32 {
                level += 1;
            }
            for i in (0..=3usize).rev() {
                let have = m.living.equipment[i + 1].is_some();
                if i < 3 && r.next_float() < chance {
                    break;
                }
                if !have {
                    if let Some(item) = equipment_for_slot(i + 1, level) {
                        m.living.equipment[i + 1] = Some(ItemStack::new(item, 1, 0));
                    }
                }
            }
        }
    }

    /// `MobEntity.enchantEquipment()`.
    fn mob_enchant_equipment(&mut self, m: &mut PathMob) {
        let diff = self.local_difficulty(floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
        let r = &m.living.random;
        if m.living.equipment[0].is_some() && r.next_float() < 0.25f32 * diff {
            let xp = (5.0f32 + diff * r.next_int_bounded(18) as f32) as i32;
            add_random_enchantment(r, m.living.equipment[0].as_mut().expect("some"), xp);
        }
        for i in 0..4usize {
            if m.living.equipment[i + 1].is_some() && r.next_float() < 0.5f32 * diff {
                let xp = (5.0f32 + diff * r.next_int_bounded(18) as f32) as i32;
                add_random_enchantment(r, m.living.equipment[i + 1].as_mut().expect("some"), xp);
            }
        }
    }

    /// The Halloween pumpkin of a zombie's or skeleton's `initialize`.
    fn mob_halloween_helmet(&mut self, m: &mut PathMob) {
        if m.living.equipment[4].is_none() {
            let (month, day) = self.calendar;
            if month == 10 && day == 31 && m.living.random.next_float() < 0.25f32 {
                let lit = m.living.random.next_float() < 0.1f32;
                m.living.equipment[4] = Some(ItemStack::new(if lit { 91 } else { 86 }, 1, 0));
                m.living.drop_chances[4] = 0.0;
            }
        }
    }

    /// `initialize(data)` of a spawned monster: returns the data for the next mob of the group.
    pub(super) fn monster_initialize(&mut self, m: &mut PathMob, data: &mut Option<SpawnData>) {
        match m.kind {
            MobKind::Creeper | MobKind::Slime | MobKind::Enderman => Self::mob_initialize(m),
            MobKind::Zombie => {
                Self::mob_initialize(m);
                let diff = self.local_difficulty(floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
                m.living.pickup_loot = m.living.random.next_float() < 0.55f32 * diff;
                if data.is_none() {
                    let baby = self.random.next_float() < 0.05f32;
                    let villager = self.random.next_float() < 0.05f32;
                    *data = Some(SpawnData::Zombie { baby, villager });
                }
                if let Some(SpawnData::Zombie { baby, villager }) = *data {
                    if villager {
                        m.zombie_villager = true;
                    }
                    if baby {
                        self.zombie_set_baby(m);
                    }
                }
                self.mob_add_random_equipment(m);
                // ZombieEntity.addRandomEquipment: a rare iron sword or shovel
                if m.living.random.next_float() < if self.difficulty == 3 { 0.05f32 } else { 0.01f32 } {
                    let item = if m.living.random.next_int_bounded(3) == 0 { 267 } else { 256 };
                    m.living.equipment[0] = Some(ItemStack::new(item, 1, 0));
                }
                self.mob_enchant_equipment(m);
                self.mob_halloween_helmet(m);
                // KNOCKBACK_RESISTANCE "Random spawn bonus", operation 0 (base 0, clamped to 0 .. 1)
                let kb = m.living.random.next_double() * 0.05f32 as f64;
                m.living.kb_resist = kb.clamp(0.0, 1.0);
                let z = m.living.random.next_double() * 1.5;
                Self::add_follow_modifier(m, "Random zombie-spawn bonus", z, 2);
                if m.living.random.next_float() < diff * 0.05f32 {
                    let _ = m.living.random.next_double();
                    let _ = m.living.random.next_double();
                    panic!("a leader zombie is not ported");
                }
            }
            MobKind::Skeleton => {
                Self::mob_initialize(m);
                // the range goal joins the melee goal of the constructor (priority 4 both)
                m.goals.goals.push((
                    4,
                    crate::entity::Goal::ProjectileAttack { target: None, ticks_until_next_attack: -1, speed: 1.0, seen_target_ticks: 0, min_cooldown: 20, max_cooldown: 60, attack_range: 15.0 },
                ));
                self.mob_add_random_equipment(m);
                m.living.equipment[0] = Some(ItemStack::new(261, 1, 0));
                self.mob_enchant_equipment(m);
                let diff = self.local_difficulty(floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
                m.living.pickup_loot = m.living.random.next_float() < 0.55f32 * diff;
                self.mob_halloween_helmet(m);
            }
            MobKind::Spider => {
                Self::mob_initialize(m);
                if self.random.next_int_bounded(100) == 0 {
                    panic!("a spider jockey is not ported");
                }
                if data.is_none() {
                    let mut effect = 0;
                    if self.difficulty > 2 {
                        let diff = self.local_difficulty(floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
                        if self.random.next_float() < 0.1f32 * diff {
                            let r = self.random.next_int_bounded(5);
                            effect = if r <= 1 { 1 } else if r <= 2 { 5 } else if r <= 3 { 10 } else { 14 };
                        }
                    }
                    *data = Some(SpawnData::Spider { effect });
                }
                if let Some(SpawnData::Spider { effect }) = *data {
                    if effect > 0 {
                        // addStatusEffect(new StatusEffectInstance(effect, Integer.MAX_VALUE)); strength refuses (its attack
                        // damage modifier is not ported)
                        self.mob_add_effect(&mut m.living, crate::entity::EffectInstance::new(effect, i32::MAX, 0));
                    }
                }
            }
            other => panic!("initializing a {other:?} is not ported"),
        }
    }

    /// `ZombieEntity.setBaby(true)`: synced data 12 and the baby speed boost (operation 1, 0.5).
    fn zombie_set_baby(&mut self, m: &mut PathMob) {
        m.zombie_baby = true;
        m.living.baby = true;
        m.living.speed_mods.retain(|x| x.id != BABY_SPEED_ID);
        m.living.speed_mods.push(AttrMod { name: mc_jvm::JString::from("Baby speed boost"), amount: 0.5, operation: 1, id: BABY_SPEED_ID });
        m.living.speed_dirty = true;
    }
}
