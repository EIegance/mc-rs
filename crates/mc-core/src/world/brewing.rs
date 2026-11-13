//! Brewing stands, cauldrons and glass bottles (D162): `BrewingStandBlockEntity.tick` (the 400-tick brew, `canBrew`,
//! `brew`, the potion bits of the block's metadata), the stand's slots for its menu, `GlassBottleItem.startUsing`,
//! `CauldronBlock` (`use` with a water bucket, a glass bottle and leather armour; the rain; the collision boxes) and
//! `BrewingStandBlock`'s collision boxes.
//!
//! Not ported (panics): a brewing stand as a hopper's inventory, a named stand (`setCustomName` on placement), creative
//! players using a glass bottle or a cauldron, adventure-mode placement.

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::{Aabb, Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::potion;

/// `BrewingStandBlockEntity.applyIngredient(metadata, ingredient)`: the metadata after the ingredient (unchanged when
/// the item is no potion ingredient).
fn apply_ingredient(metadata: i32, ingredient: &ItemStack) -> i32 {
    match potion::ingredient_of(ingredient.id) {
        Some(s) => potion::apply_ingredient(metadata, s),
        None => metadata,
    }
}

/// `BrewingStandBlockEntity.canBrew()` over the four slots (the effect lists `PotionItem` caches per metadata are
/// compared by reference where Java does: two lists of one metadata are one object, a missing list is `null`).
fn can_brew(inv: &[Option<ItemStack>]) -> bool {
    let Some(ing) = inv[3].as_ref().filter(|s| s.size > 0) else { return false };
    if !potion::is_potion_ingredient(ing.id) {
        return false;
    }
    for slot in &inv[0..3] {
        let Some(s) = slot.as_ref().filter(|s| s.id == 373) else { continue };
        let old = s.metadata;
        let new = apply_ingredient(old, ing);
        if !potion::is_splash(old) && potion::is_splash(new) {
            return true;
        }
        let (l_old, l_new) = (potion::status_effects(old), potion::status_effects(new));
        // var6 != var7 (references): the same metadata is the same list; two missing lists are both null
        let ref_ne = old != new && !(l_old.is_none() && l_new.is_none());
        if (old <= 0 || ref_ne) && (l_old.is_none() || l_old != l_new && l_new.is_some()) && old != new {
            return true;
        }
    }
    false
}

/// `BrewingStandBlockEntity.findHasPotion()`: bit `i` set for a stack in potion slot `i`.
fn find_has_potion(inv: &[Option<ItemStack>]) -> i32 {
    let mut v = 0;
    for (i, s) in inv[0..3].iter().enumerate() {
        if s.is_some() {
            v |= 1 << i;
        }
    }
    v
}

impl World {
    /// The brew time of the brewing stand block entity that left the world at (x, y, z) last: an open menu of it still reads it.
    pub fn gone_brewing(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        self.gone_stands.iter().find(|g| g.0 == (x, y, z)).map(|g| g.1)
    }

    /// The brewing stand's four slots and its timer.
    pub fn brewing_state(&mut self, x: i32, y: i32, z: i32) -> Option<(Vec<Option<ItemStack>>, i32)> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::BrewingStand(b)) => Some((b.inventory.clone(), b.timer)),
            _ => None,
        }
    }

    /// Puts the stand's slots back after a menu worked on them (no `setItem` cap: `BrewingStandBlockEntity.setItem`
    /// stores whatever it is given); a changed stand is marked dirty (`InventorySlot.markDirty`).
    pub fn brewing_store(&mut self, x: i32, y: i32, z: i32, items: &[Option<ItemStack>]) {
        let changed = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::BrewingStand(b)) => {
                let differs = b.inventory.iter().zip(items).any(|(a, c)| match (a, c) {
                    (None, None) => false,
                    (Some(a), Some(c)) => a.id != c.id || a.size != c.size || a.metadata != c.metadata,
                    _ => true,
                });
                b.inventory = items.to_vec();
                differs
            }
            _ => false,
        };
        if changed {
            self.block_entity_mark_dirty(x, y, z);
        }
    }

    /// `BrewingStandBlockEntity.tick()`.
    pub(super) fn brewing_tick(&mut self, x: i32, y: i32, z: i32) {
        let (timer, ingredient, inv, has_potion) = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::BrewingStand(b)) => (b.timer, b.ingredient, b.inventory.clone(), b.has_potion),
            _ => return,
        };
        if timer > 0 {
            let t = timer - 1;
            self.set_brewing_fields(x, y, z, t, ingredient);
            if t == 0 {
                self.brew(x, y, z);
                self.block_entity_mark_dirty(x, y, z);
            } else if !can_brew(&inv) || ingredient != inv[3].as_ref().expect("the ingredient").id {
                // (canBrew is false for a missing ingredient: the id is read only when it is there)
                self.set_brewing_fields(x, y, z, 0, ingredient);
                self.block_entity_mark_dirty(x, y, z);
            }
        } else if can_brew(&inv) {
            self.set_brewing_fields(x, y, z, 400, inv[3].as_ref().expect("the ingredient").id);
        }
        let has = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::BrewingStand(b)) => find_has_potion(&b.inventory),
            _ => return,
        };
        if has != has_potion {
            if let Some(BlockEntity::BrewingStand(b)) = self.get_block_entity(x, y, z) {
                b.has_potion = has;
            }
            self.set_block_metadata(x, y, z, has, 2);
        }
    }

    fn set_brewing_fields(&mut self, x: i32, y: i32, z: i32, timer: i32, ingredient: i32) {
        if let Some(BlockEntity::BrewingStand(b)) = self.get_block_entity(x, y, z) {
            b.timer = timer;
            b.ingredient = ingredient;
        }
    }

    /// `BrewingStandBlockEntity.brew()`.
    fn brew(&mut self, x: i32, y: i32, z: i32) {
        let Some(BlockEntity::BrewingStand(b)) = self.get_block_entity(x, y, z) else { return };
        if !can_brew(&b.inventory) {
            return;
        }
        let ing = b.inventory[3].clone().expect("the ingredient");
        for i in 0..3 {
            let Some(s) = b.inventory[i].as_mut().filter(|s| s.id == 373) else { continue };
            let old = s.metadata;
            let new = apply_ingredient(old, &ing);
            let (l_old, l_new) = (potion::status_effects(old), potion::status_effects(new));
            // var5 == var6 (references)
            let ref_eq = old == new || (l_old.is_none() && l_new.is_none());
            if old > 0 && ref_eq || l_old.is_some() && (l_old == l_new || l_new.is_none()) {
                if !potion::is_splash(old) && potion::is_splash(new) {
                    s.metadata = new;
                }
            } else if old != new {
                s.metadata = new;
            }
        }
        // no potion ingredient has a recipe remainder: one fewer
        let st = b.inventory[3].as_mut().expect("the ingredient");
        st.size -= 1;
        if st.size <= 0 {
            b.inventory[3] = None;
        }
    }

    // ---- glass bottles

    /// `ServerPlayerInteractionManager.useItem` for a glass bottle (`GlassBottleItem.startUsing`): the water block the
    /// player looks at (liquids count) turns the bottle into a water bottle: the stack's last bottle becomes the potion,
    /// else one fewer and a potion into the inventory (dropped when it is full). True when the stack changed (the
    /// caller sends the menu again).
    pub fn player_use_glass_bottle(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        // the held stack stays in its slot while it is used (vanilla decrements it in place): the potion put into the
        // inventory goes to another slot, never over the bottles
        let mut stack = p.inventory.items[sel].clone().expect("the held glass bottle");
        let (old_size, old_damage) = (stack.size, stack.metadata);
        let mut replaced: Option<ItemStack> = None;
        if let Some(h) = self.player_use_target(p, true).filter(|h| self.can_modify(h.x, h.z)) {
            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
            if self.get_material(h.x, h.y, h.z) == crate::block_table::Material::Water {
                stack.size -= 1;
                if stack.size <= 0 {
                    replaced = Some(ItemStack::new(373, 1, 0));
                } else {
                    p.inventory.items[sel] = Some(stack.clone());
                    let mut potion = ItemStack::new(373, 1, 0);
                    if !p.inventory.add_item(&mut potion, p.abilities.creative_mode) {
                        self.player_drop_item(p, ItemStack::new(373, 1, 0));
                    }
                }
            }
        }
        let changed = replaced.is_some() || stack.size != old_size || stack.metadata != old_damage;
        let mut result = replaced.unwrap_or(stack);
        if p.abilities.creative_mode && changed {
            super::tools::creative_use_item_restore(&mut result, old_size, old_damage);
        }
        p.inventory.items[sel] = if result.size == 0 { None } else { Some(result) };
        changed
    }

    // ---- cauldrons

    /// `CauldronBlock.use` (the server's part). True always (`use` returns true after the early `null` stack).
    pub(super) fn cauldron_use(&mut self, x: i32, y: i32, z: i32, p: &mut PlayerEntity) {
        let sel = p.held_idx();
        let Some(held) = p.inventory.items[sel].clone() else { return };
        let level = self.get_block_metadata(x, y, z);
        if held.id == 326 {
            if level < 3 {
                if !p.abilities.creative_mode {
                    p.inventory.items[sel] = Some(ItemStack::new(325, 1, 0));
                }
                self.set_block_metadata(x, y, z, 3, 2);
                self.update_neighbor_comparators(x, y, z, 118);
                self.bp_stat(p.base.id, crate::bp_ext::stats::FILL_CAULDRON, 1);
            }
            return;
        }
        if held.id == 374 {
            if level > 0 {
                let mut potion = ItemStack::new(373, 1, 0);
                if !p.inventory.add_item(&mut potion, p.abilities.creative_mode) {
                    let it = crate::entity::ItemEntity::new(x as f64 + 0.5, y as f64 + 1.5, z as f64 + 0.5, ItemStack::new(373, 1, 0));
                    self.add_entity(Entity::Item(it));
                } else {
                    // ServerPlayerEntity.setMenu(playerMenu): the menu is sent again
                    self.player_menu_snapshot(p);
                }
                let st = p.inventory.items[sel].as_mut().expect("the held stack");
                st.size -= 1;
                if st.size <= 0 {
                    p.inventory.items[sel] = None;
                }
                self.set_block_metadata(x, y, z, level - 1, 2);
                self.update_neighbor_comparators(x, y, z, 118);
                self.bp_stat(p.base.id, crate::bp_ext::stats::USE_CAULDRON, 1);
            }
        } else if level > 0 && (298..=301).contains(&held.id) {
            // ArmorItem.removeColor (leather): the "color" of the "display" tag
            if let Some(n) = p.inventory.items[sel].as_mut().and_then(|s| s.nbt.as_mut()) {
                if let Some(d) = n.get_compound_mut("display") {
                    d.remove("color");
                }
            }
            self.set_block_metadata(x, y, z, level - 1, 2);
            self.update_neighbor_comparators(x, y, z, 118);
            self.bp_stat(p.base.id, crate::bp_ext::stats::USE_CAULDRON, 1);
        }
    }

    /// `ServerPlayerEntity.setMenu(playerMenu)`: the contents of the player's own menu as they are now (and the cursor)
    /// are sent; the packets are made when the event is drained, from this snapshot.
    pub fn player_menu_snapshot(&mut self, p: &PlayerEntity) {
        let items: Vec<Option<ItemStack>> = (0..p.menu.slots()).map(|s| crate::menu::slot_of(&p.inventory, &p.menu, s).cloned()).collect();
        self.menu_snapshots.push_back((items, p.inventory.cursor.clone()));
        self.entity_notify(EntityEvent::PlayerMenuContents { player: p.base.id });
    }

    /// `CauldronBlock.randomPrecipitationTick` (`fillWithRain`): one in twenty fills a level.
    pub(super) fn cauldron_rain(&mut self, x: i32, y: i32, z: i32) {
        if self.random.next_int_bounded(20) == 1 {
            let m = self.get_block_metadata(x, y, z);
            if m < 3 {
                self.set_block_metadata(x, y, z, m + 1, 2);
            }
        }
    }

    // ---- collision boxes

    /// `CauldronBlock.addCollisions`: the floor (5/16 high) and four 1/8 walls, each added if it meets the box; the
    /// bounds are left a full cube (`resetShape`).
    pub(super) fn cauldron_collisions(&mut self, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let w = 0.125f32;
        let boxes: [[f32; 6]; 5] = [
            [0.0, 0.0, 0.0, 1.0, 0.3125, 1.0],
            [0.0, 0.0, 0.0, w, 1.0, 1.0],
            [0.0, 0.0, 0.0, 1.0, 1.0, w],
            [1.0 - w, 0.0, 0.0, 1.0, 1.0, 1.0],
            [0.0, 0.0, 1.0 - w, 1.0, 1.0, 1.0],
        ];
        for s in boxes {
            let c = Aabb::new(x as f64 + s[0] as f64, y as f64 + s[1] as f64, z as f64 + s[2] as f64, x as f64 + s[3] as f64, y as f64 + s[4] as f64, z as f64 + s[5] as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        }
        self.block_bounds.insert(118, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    /// `BrewingStandBlock.addCollisions`: the rod, then the base slab (`resetShape`: 1/8 high, left as the bounds).
    pub(super) fn brewing_collisions(&mut self, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let boxes: [[f32; 6]; 2] = [[0.4375, 0.0, 0.4375, 0.5625, 0.875, 0.5625], [0.0, 0.0, 0.0, 1.0, 0.125, 1.0]];
        for s in boxes {
            let c = Aabb::new(x as f64 + s[0] as f64, y as f64 + s[1] as f64, z as f64 + s[2] as f64, x as f64 + s[3] as f64, y as f64 + s[4] as f64, z as f64 + s[5] as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        }
        self.block_bounds.insert(117, [0.0, 0.0, 0.0, 1.0, 0.125, 1.0]);
    }
}
