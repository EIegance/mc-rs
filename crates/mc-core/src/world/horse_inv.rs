//! The tame horse (D167): its inventory (`AnimalInventory`: the saddle, the armour, a donkey's or mule's chest) with the
//! listener `onInventoryChanged` (`updateSaddle`, the leather and armour sounds), the chest, the items dropped on death,
//! and breeding (`canBreed`, `canBreedWith`, `makeChild`), bug-for-bug.

use super::*;
use crate::entity::{Entity, EntityBase, HorseState, LivingBase, MobKind, PathMob};
use crate::item::ItemStack;

/// `HORSE_ARMOR_PROTECTION[tier]`.
const HORSE_ARMOR_PROTECTION: [i32; 4] = [0, 5, 7, 11];

/// `HorseBaseEntity.isHorseArmor(id)`: iron, golden or diamond horse armour.
pub fn is_horse_armor(id: i32) -> bool {
    matches!(id, 417..=419)
}

/// `getArmorTier(stack)`.
fn armor_tier_of(stack: &Option<ItemStack>) -> i32 {
    match stack {
        None => 0,
        Some(s) if s.id == 417 => 1,
        Some(s) if s.id == 418 => 2,
        Some(s) if s.id == 419 => 3,
        _ => 0,
    }
}

impl HorseState {
    /// `getInventorySize()`: 17 for a donkey or mule with a chest, else 2.
    pub fn inventory_size(&self) -> usize {
        if self.flag(8) && (self.htype == 1 || self.htype == 2) {
            17
        } else {
            2
        }
    }

    /// `canHaveArmor()`: only a horse.
    pub fn can_have_armor(&self) -> bool {
        self.htype == 0
    }

    /// `canHaveChest()`: a donkey or a mule.
    pub fn can_have_chest(&self) -> bool {
        self.htype == 1 || self.htype == 2
    }

    /// `noLove()`: zombie and skeleton horses, mules.
    pub fn no_love(&self) -> bool {
        self.htype == 3 || self.htype == 4 || self.htype == 2
    }
}

impl World {
    /// `updateSaddle()` (on the server): `setSaddled(slot 0 is used)`, and for a horse `setArmorTier(slot 1's tier)`;
    /// the armour protection follows the tier.
    pub fn horse_update_saddle(l: &mut LivingBase) {
        let h = l.horse.as_mut().expect("a horse");
        let saddled = h.inventory[0].is_some();
        h.set_flag(4, saddled);
        if h.can_have_armor() {
            h.armor = armor_tier_of(&h.inventory[1]);
        }
        l.armor = HORSE_ARMOR_PROTECTION[h.armor as usize];
    }

    /// `updateInventory()`: a new inventory of the size due now with the old stacks copied over (up to the smaller size),
    /// then `updateSaddle()`. The new inventory has no listener yet while it is filled.
    pub fn horse_update_inventory(l: &mut LivingBase) {
        let h = l.horse.as_mut().expect("a horse");
        let size = h.inventory_size();
        let mut new: Vec<Option<ItemStack>> = vec![None; size];
        for (i, slot) in new.iter_mut().enumerate().take(h.inventory.len().min(size)) {
            *slot = h.inventory[i].as_ref().map(|s| s.copy());
        }
        h.inventory = new;
        Self::horse_update_saddle(l);
    }

    /// `onInventoryChanged(inventory)` of a horse that was `before_tier` armoured and `was_saddled`, after the inventory
    /// changed: `updateSaddle()` and, past 20 ticks, the armour sound (a first armour) and the leather sound (a new saddle).
    pub(super) fn horse_inventory_changed(&mut self, e: &EntityBase, l: &mut LivingBase, before_tier: i32, was_saddled: bool) {
        Self::horse_update_saddle(l);
        if e.ticks > 20 {
            let h = l.horse.as_ref().expect("a horse");
            let (tier, saddled) = (h.armor, h.flag(4));
            if before_tier == 0 && before_tier != tier {
                self.living_sound(e, "mob.horse.armor", 0.5f32, 1.0f32);
            }
            if !was_saddled && saddled {
                self.living_sound(e, "mob.horse.leather", 0.5f32, 1.0f32);
            }
        }
    }

    /// The inventory's slot set to a stack by something other than the menu (`SimpleInventory.setItem(slot, stack)`: the
    /// stack is cut to 64, the listener runs).
    pub fn horse_set_slot(&mut self, horse: u64, slot: usize, stack: Option<ItemStack>) {
        let Some((mut m, live)) = self.take_horse_object(horse) else { return };
        let h = m.living.horse.as_mut().expect("a horse");
        let (tier, saddled) = (h.armor, h.flag(4));
        let mut stack = stack;
        if let Some(s) = stack.as_mut() {
            if s.size > 64 {
                s.size = 64;
            }
        }
        h.inventory[slot] = stack;
        let PathMob { base, living, .. } = &mut m;
        self.horse_inventory_changed(base, living, tier, saddled);
        self.put_horse_object(horse, m, live);
    }

    /// The inventory of the horse `horse` as the menu left it after a click: the slots differing from the horse's are
    /// replaced, then the listener runs once (the leather / armour sounds are by the change from before to after).
    pub fn horse_store_inventory(&mut self, horse: u64, items: &[Option<ItemStack>]) {
        let Some((mut m, live)) = self.take_horse_object(horse) else { return };
        let h = m.living.horse.as_mut().expect("a horse");
        // (a menu over a horse killed with a chest shows only the first 2 of its 17 slots)
        assert!(items.len() <= h.inventory.len(), "the horse's inventory changed size under its menu");
        let (tier, saddled) = (h.armor, h.flag(4));
        h.inventory.splice(..items.len(), items.iter().cloned());
        let PathMob { base, living, .. } = &mut m;
        self.horse_inventory_changed(base, living, tier, saddled);
        self.put_horse_object(horse, m, live);
    }

    /// The horse object `horse` for a change by its menu: the entity (taken out of the map) or, once it left the world, the object
    /// that left ([`World::ghosts`]: `HorseMenu` keeps its inventory and the horse's listener alive). `None` when not even that is
    /// kept any more (2048 mobs left since): the menu then works on its own copy of the slots, as the orphan's changes cannot be seen.
    fn take_horse_object(&mut self, horse: u64) -> Option<(PathMob, bool)> {
        match self.entity_map.remove(&horse) {
            Some(Entity::PathMob(m)) => Some((*m, true)),
            Some(other) => {
                self.entity_map.insert(horse, other);
                None
            }
            None => match self.ghosts.get(&horse) {
                Some(Entity::PathMob(m)) if m.living.horse.is_some() => Some(((**m).clone(), false)),
                _ => None,
            },
        }
    }

    /// Puts back what [`World::take_horse_object`] took.
    fn put_horse_object(&mut self, horse: u64, m: PathMob, live: bool) {
        if live {
            self.entity_map.insert(horse, Entity::PathMob(Box::new(m)));
        } else {
            self.ghosts.insert(horse, Entity::PathMob(Box::new(m)));
        }
    }

    /// The horse's inventory, for the menu (the object that left the world once the horse is gone). With `bp_dupe_guards` a horse that
    /// has died or is removed has none: `die` dropped its stacks as clones, and vanilla hands the *same* stacks to the item entities
    /// (a later pickup shrinks the menu's copy), so the viewer's menu must not keep serving them.
    pub fn horse_inventory(&self, horse: u64) -> Option<Vec<Option<ItemStack>>> {
        // (a horse that left the world only has its ghost: with the guard that is no longer a horse to serve)
        let found = if self.backports.is(mc_backports::Feature::DupeGuards) { self.entity_map.get(&horse) } else { self.entity_or_ghost(horse) };
        match found {
            Some(Entity::PathMob(m)) if self.backports.is(mc_backports::Feature::DupeGuards) && (m.base.removed || m.living.health <= 0.0) => None,
            Some(Entity::PathMob(m)) => m.living.horse.as_ref().map(|h| h.inventory.clone()),
            _ => None,
        }
    }

    /// `HorseBaseEntity.dropInventoryAndChest()` (`die`): every stack of the inventory is dropped (`dropItem(stack, 0)`),
    /// then the chest (a chest item) and the chest flag cleared.
    pub(super) fn horse_drop_inventory_and_chest(&mut self, e: &EntityBase, l: &mut LivingBase) {
        let items: Vec<ItemStack> = l.horse.as_ref().expect("a horse").inventory.iter().flatten().cloned().collect();
        for st in items {
            self.entity_drop_stack(e, st, 0.0);
        }
        let h = l.horse.as_mut().expect("a horse");
        if h.flag(8) {
            self.entity_drop_stack(e, ItemStack::new(54, 1, 0), 0.0);
            let h = l.horse.as_mut().expect("a horse");
            h.set_flag(8, false);
        }
    }

    /// `canBreed()`: no rider or vehicle, tame, an adult, not a zombie / skeleton horse / mule, full health.
    pub(super) fn horse_can_breed(e: &EntityBase, l: &LivingBase, age: i32) -> bool {
        let h = l.horse.as_ref().expect("a horse");
        e.rider.is_none() && e.vehicle.is_none() && h.flag(2) && age >= 0 && !h.no_love() && l.health >= l.max_health
    }

    /// `HorseBaseEntity.canBreedWith(other)` for the horse `e` / `l` (age `age`) and the mob `other` (not itself, same class
    /// was checked by the caller): both can breed, and both are the same type or a horse and a donkey.
    pub(super) fn horse_can_breed_with(e: &EntityBase, l: &LivingBase, age: i32, other: &PathMob) -> bool {
        let Some(oh) = other.living.horse.as_ref() else { return false };
        if !(Self::horse_can_breed(e, l, age) && Self::horse_can_breed(&other.base, &other.living, other.age)) {
            return false;
        }
        let (a, b) = (l.horse.as_ref().expect("a horse").htype, oh.htype);
        a == b || a == 0 && b == 1 || a == 1 && b == 0
    }

    /// `HorseBaseEntity.makeChild(mate)`: the foal (not yet placed). The type: the same as both parents' or a mule for a
    /// horse with a donkey; a horse's variant is the colour from either parent or a random one (`nextInt(9)`) and the
    /// markings likewise (`nextInt(5)`); health, jump strength and speed are a third of the parents' bases and a bonus drawn
    /// from the mother's Random. The foal keeps the health the constructor gave it (53, as a plain horse).
    pub(super) fn horse_make_child(&mut self, l: &mut LivingBase, mate: &PathMob) -> PathMob {
        let mut child = self.new_animal(MobKind::Horse, 0.0, 0.0, 0.0);
        let (var4, my_variant, my_health, my_jump, my_speed) = {
            let h = l.horse.as_ref().expect("a horse");
            (h.htype, h.variant, h.max_health_base.unwrap_or(l.max_health as f64), h.jump_base, l.movement_speed)
        };
        let mh = mate.living.horse.as_ref().expect("a horse");
        let var5 = mh.htype;
        let mut var6 = 0;
        if var4 == var5 {
            var6 = var4;
        } else if var4 == 0 && var5 == 1 || var4 == 1 && var5 == 0 {
            var6 = 2;
        }
        if var6 == 0 {
            let var8 = l.random.next_int_bounded(9);
            let mut var7 = if var8 < 4 {
                my_variant & 0xFF
            } else if var8 < 8 {
                mh.variant & 0xFF
            } else {
                l.random.next_int_bounded(7)
            };
            let var9 = l.random.next_int_bounded(5);
            if var9 < 4 {
                var7 |= my_variant & 0xFF00;
            } else if var9 < 8 {
                var7 |= mh.variant & 0xFF00;
            } else {
                var7 |= l.random.next_int_bounded(5) << 8 & 0xFF00;
            }
            child.living.horse.as_mut().expect("a horse").variant = var7;
        }
        child.living.horse.as_mut().expect("a horse").htype = var6;
        // getChildHealthBonus() is a float: 15.0F + nextInt(8) + nextInt(9)
        let health_bonus = Self::horse_health_bonus(l) as f64;
        let var14 = my_health + mh.max_health_base.unwrap_or(mate.living.max_health as f64) + health_bonus;
        let base = var14 / 3.0;
        child.living.max_health = base as f32;
        let ch = child.living.horse.as_mut().expect("a horse");
        ch.max_health_base = Some(base);
        let var15 = my_jump + mh.jump_base + Self::horse_jump_bonus(l);
        // (setBase marks the attribute dirty only when the value changes)
        if var15 / 3.0 != ch.jump_base {
            ch.jump_base = var15 / 3.0;
            ch.note_changed("horse.jumpStrength");
        }
        let var11 = my_speed + mate.living.movement_speed + Self::horse_speed_bonus(l);
        child.living.movement_speed = var11 / 3.0;
        child
    }
}
