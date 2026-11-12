//! The dispenser's behaviours (`DispenserBlock.BEHAVIORS`, D165), bug-for-bug: `DispenseItemBehavior.dispense` (the
//! behaviour, then `playSound`, then `doWorldEvent(2000, direction)`), the projectile behaviours (arrow, egg, snowball,
//! experience bottle, splash potion), spawn eggs, fireworks, fire charges, boats, buckets, flint and steel, bone meal /
//! dyes, TNT, minecarts and armour onto a player or mob in front; every other item is dropped (the default behaviour).
//!
//! Vanilla quirks kept: a behaviour that wraps a fallback (boats, buckets, minecarts) plays both sounds and both smoke
//! events when it falls back; the fire charge's y offset uses the direction's x; the flint-and-steel and bone-meal
//! behaviours keep a static `ignited` / `dyed` flag that a failure clears for good; a bucket stack of one more than one
//! is reset to size 1 when it places its liquid; a firework rocket shares the dispenser's stack.
//!
//! Not ported (panic): furnace / TNT / hopper minecart items, named stacks (spawn eggs, minecarts), a dispensed fireball hitting
//! an entity.

use super::*;
use crate::block_table::Material;
use crate::entity::{Aabb, Entity, FireballEntity, FireworkEntity, ThrownEntity, ThrownKind};
use crate::item::ItemStack;

const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];

/// `MobEntity.getEquipmentSlot(stack)` of an item in the dispenser registry (armour): 4 helmet .. 1 boots.
fn equipment_slot(id: i32) -> usize {
    match id {
        298..=317 => 4 - ((id - 298) % 4) as usize,
        _ => 0,
    }
}

impl World {
    /// The direction a dispenser at a block faces: `Direction.byId(metadata & 7)` (6 and 7 wrap to 0 and 1).
    pub(super) fn dispense_dir(&mut self, x: i32, y: i32, z: i32) -> usize {
        ((self.get_block_metadata(x, y, z) & 7) % 6) as usize
    }

    /// `DispenseItemBehavior.dispense`'s tail: `playSound` (the world event `sound` at the dispenser) and
    /// `doWorldEvent` (2000: the smoke, with the direction as x + 1 + (z + 1) * 3).
    fn dispense_events(&mut self, x: i32, y: i32, z: i32, sound: i32, f: usize) {
        self.do_event(None, sound, x, y, z, 0);
        self.do_event(None, 2000, x, y, z, DX[f] + 1 + (DZ[f] + 1) * 3);
    }

    /// `DispenseItemBehavior.dispenseItem` (the default): one item flies out of the face (`spawnItem(.., 6, ..)`:
    /// World.random for a speed and three Gaussians); returns the rest of the stack.
    pub(super) fn dispense_default(&mut self, x: i32, y: i32, z: i32, mut item: ItemStack) -> ItemStack {
        let f = self.dispense_dir(x, y, z);
        let (ox, oy, oz) = (DX[f], DY[f], DZ[f]);
        let px = x as f64 + 0.5 + 0.7 * ox as f64;
        let py = y as f64 + 0.5 + 0.7 * oy as f64;
        let pz = z as f64 + 0.5 + 0.7 * oz as f64;
        let mut one = item.copy();
        one.size = 1;
        item.size -= 1;
        let mut e = crate::entity::ItemEntity::new(px, py - 0.3, pz, one);
        let speed = self.random.next_double() * 0.1 + 0.2;
        let spread = 0.0075f32 as f64;
        e.base.velocity_x = ox as f64 * speed;
        e.base.velocity_y = 0.2f32 as f64;
        e.base.velocity_z = oz as f64 * speed;
        e.base.velocity_x += self.random.next_gaussian() * spread * 6.0;
        e.base.velocity_y += self.random.next_gaussian() * spread * 6.0;
        e.base.velocity_z += self.random.next_gaussian() * spread * 6.0;
        self.add_entity(Entity::Item(e));
        item
    }

    /// `new DispenseItemBehavior().dispense(source, item)`: the default drop with its sound (1000) and smoke.
    fn dispense_fallback(&mut self, x: i32, y: i32, z: i32, item: ItemStack) -> ItemStack {
        let f = self.dispense_dir(x, y, z);
        let r = self.dispense_default(x, y, z, item);
        self.dispense_events(x, y, z, 1000, f);
        r
    }

    /// The behaviour registered for the item (`getDispenseBehavior(item).dispense(source, item)`); returns the stack that
    /// goes back into the slot.
    pub(super) fn dispense_behaviour(&mut self, x: i32, y: i32, z: i32, mut item: ItemStack) -> ItemStack {
        let f = self.dispense_dir(x, y, z);
        let (tx, ty, tz) = (x + DX[f], y + DY[f], z + DZ[f]);
        // `bp_dispenser_jukebox`: a record into the empty jukebox in front (a full one, or no jukebox: the behaviours below)
        if self.backports.is(mc_backports::Feature::DispenserJukebox) && crate::bp_ext::jukebox::is_disc(item.id) && self.get_block(tx, ty, tz) == 84 {
            let mut one = item.copy();
            one.size = 1;
            if self.jukebox_insert(tx, ty, tz, &one) {
                item.size -= 1;
                self.dispense_events(x, y, z, 1000, f);
                return item;
            }
        }
        match item.id {
            // DispenseProjectileBehavior: sound 1002
            262 => {
                self.dispense_arrow(x, y, z, &mut item);
                self.dispense_events(x, y, z, 1002, f);
                item
            }
            332 | 344 => {
                let kind = if item.id == 332 { ThrownKind::Snowball } else { ThrownKind::Egg };
                self.dispense_thrown(kind, x, y, z, &mut item, 1.1f32, 6.0f32);
                self.dispense_events(x, y, z, 1002, f);
                item
            }
            384 => {
                self.dispense_thrown(ThrownKind::XpBottle, x, y, z, &mut item, 1.1f32 * 1.25f32, 6.0f32 * 0.5f32);
                self.dispense_events(x, y, z, 1002, f);
                item
            }
            373 => {
                // PotionItem.isSplashPotion(damage): bit 14
                if item.metadata & 16384 != 0 {
                    let meta = item.metadata;
                    self.dispense_thrown_potion(x, y, z, &mut item, meta);
                    self.dispense_events(x, y, z, 1002, f);
                    item
                } else {
                    self.dispense_fallback(x, y, z, item)
                }
            }
            383 => {
                let sx = x as f64 + 0.5 + DX[f] as f64;
                let sy = (y as f32 + 0.2f32) as f64;
                let sz = z as f64 + 0.5 + DZ[f] as f64;
                let name = super::spawn_eggs::egg_name(&item);
                self.spawn_egg_entity(item.metadata, sx, sy, sz, name);
                item.size -= 1;
                self.dispense_events(x, y, z, 1000, f);
                item
            }
            401 => {
                let sx = x as f64 + 0.5 + DX[f] as f64;
                let sy = (y as f32 + 0.2f32) as f64;
                let sz = z as f64 + 0.5 + DZ[f] as f64;
                // addEntity (the spawn packets carry the stack as it is now), then item.split(1). Vanilla's rocket keeps the
                // dispenser's own stack object, so a later save would show the decrement: not modelled
                let rocket = FireworkEntity::new(sx, sy, sz, Some(&item), self.entity_randoms);
                let rid = self.add_entity_id(Entity::Firework(rocket));
                item.size -= 1;
                self.firework_share_item(rid, &item);
                self.dispense_events(x, y, z, 1002, f);
                item
            }
            385 => {
                // the dispense position (block + 0.5 + 0.7 * direction), plus 0.3F of the direction (the y offset takes the
                // direction's x: vanilla's slip)
                let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
                let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
                let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
                let fx = px + (DX[f] as f32 * 0.3f32) as f64;
                let fy = py + (DX[f] as f32 * 0.3f32) as f64;
                let fz = pz + (DZ[f] as f32 * 0.3f32) as f64;
                let ax = self.random.next_gaussian() * 0.05 + DX[f] as f64;
                let ay = self.random.next_gaussian() * 0.05 + DY[f] as f64;
                let az = self.random.next_gaussian() * 0.05 + DZ[f] as f64;
                let mut ball = FireballEntity::new(true, self.entity_randoms);
                ball.base.set_position(fx, fy, fz);
                let len = crate::math_helper::sqrt_d(ax * ax + ay * ay + az * az) as f64;
                ball.accel = (mc_jvm::java_math::div(ax, len) * 0.1, mc_jvm::java_math::div(ay, len) * 0.1, mc_jvm::java_math::div(az, len) * 0.1);
                // SmallFireballEntity's constructor ends with setSize(0.3125F, 0.3125F): the box keeps its corner
                ball.base.set_size(0.3125f32, 0.3125f32);
                self.add_entity(Entity::Fireball(ball));
                item.size -= 1;
                self.dispense_events(x, y, z, 1009, f);
                item
            }
            333 => {
                let bx = x as f64 + 0.5 + (DX[f] as f32 * 1.125f32) as f64;
                let by = y as f64 + 0.5 + (DY[f] as f32 * 1.125f32) as f64;
                let bz = z as f64 + 0.5 + (DZ[f] as f32 * 1.125f32) as f64;
                let here = self.get_material(tx, ty, tz);
                let off = if here == Material::Water {
                    1.0
                } else if here == Material::Air && self.get_material(tx, ty - 1, tz) == Material::Water {
                    0.0
                } else {
                    // the fallback's own dispense (drop, sound, smoke), then the boat behaviour's sound and smoke again
                    let r = self.dispense_fallback(x, y, z, item);
                    self.dispense_events(x, y, z, 1000, f);
                    return r;
                };
                let mut boat = self.new_boat(bx, by + off, bz);
                if let (Entity::Boat(bt), true) = (&mut boat, crate::bp_ext::boats::on(self.backports)) {
                    // (`bp_boats`: the boat leaves along the dispenser's facing)
                    bt.base.yaw = crate::bp_ext::boats::dispense_heading(DX[f], DZ[f]);
                    bt.last_yaw = bt.base.yaw;
                }
                self.add_entity(boat);
                item.size -= 1;
                self.dispense_events(x, y, z, 1000, f);
                item
            }
            326 | 327 => {
                let liquid = if item.id == 326 { 8 } else { 10 };
                if self.bucket_place(liquid, tx, ty, tz) {
                    item.id = 325;
                    item.size = 1;
                    // (the stack keeps its damage and tag)
                    self.dispense_events(x, y, z, 1000, f);
                    item
                } else {
                    let r = self.dispense_fallback(x, y, z, item);
                    self.dispense_events(x, y, z, 1000, f);
                    r
                }
            }
            325 => {
                let mat = self.get_material(tx, ty, tz);
                let meta = self.get_block_metadata(tx, ty, tz);
                let filled = if mat == Material::Water && meta == 0 {
                    326
                } else if mat == Material::Lava && meta == 0 {
                    327
                } else {
                    // super.dispenseItem: the default drop; the behaviour's own sound and smoke follow
                    let r = self.dispense_default(x, y, z, item);
                    self.dispense_events(x, y, z, 1000, f);
                    return r;
                };
                self.set_block_with_metadata(tx, ty, tz, 0, 0, 3);
                item.size -= 1;
                if item.size == 0 {
                    item.id = filled;
                    item.size = 1;
                } else if self.dispenser_insert_item(x, y, z, ItemStack::new(filled, 1, 0)) < 0 {
                    self.dispense_fallback(x, y, z, ItemStack::new(filled, 1, 0));
                }
                self.dispense_events(x, y, z, 1000, f);
                item
            }
            259 => {
                if self.get_block(tx, ty, tz) == 0 {
                    self.set_block_with_metadata(tx, ty, tz, 51, 0, 3);
                    // ItemStack.takeDamage(1, World.random): Unbreaking lets the point be ignored (one draw per level check)
                    if self.stack_take_damage(&mut item, 1) {
                        item.size = 0;
                    }
                } else if self.get_block(tx, ty, tz) == 46 {
                    self.tnt_ignite(tx, ty, tz);
                    self.set_block_with_metadata(tx, ty, tz, 0, 0, 3);
                } else {
                    self.dispense_ignited = false;
                }
                let sound = if self.dispense_ignited { 1000 } else { 1001 };
                self.dispense_events(x, y, z, sound, f);
                item
            }
            351 => {
                if item.metadata == 15 {
                    if self.fertilize(&mut item, tx, ty, tz) {
                        self.do_event(None, 2005, tx, ty, tz, 0);
                    } else {
                        self.dispense_dyed = false;
                    }
                    let sound = if self.dispense_dyed { 1000 } else { 1001 };
                    self.dispense_events(x, y, z, sound, f);
                    item
                } else {
                    let r = self.dispense_default(x, y, z, item);
                    let sound = if self.dispense_dyed { 1000 } else { 1001 };
                    self.dispense_events(x, y, z, sound, f);
                    r
                }
            }
            46 => {
                let t = crate::entity::PrimedTntEntity::new((tx as f32 + 0.5f32) as f64, (ty as f32 + 0.5f32) as f64, (tz as f32 + 0.5f32) as f64);
                self.add_entity(Entity::PrimedTnt(t));
                item.size -= 1;
                self.dispense_events(x, y, z, 1000, f);
                item
            }
            328 | 342 | 343 | 407 | 408 => {
                let variant = Self::minecart_item_variant(item.id);
                let cx = x as f64 + 0.5 + (DX[f] as f32 * 1.125f32) as f64;
                let cy = y as f64 + 0.5 + (DY[f] as f32 * 1.125f32) as f64;
                let cz = z as f64 + 0.5 + (DZ[f] as f32 * 1.125f32) as f64;
                let there = self.get_block(tx, ty, tz);
                let off = if super::vehicles::is_rail(there) {
                    0.0
                } else if there == 0 && super::vehicles::is_rail(self.get_block(tx, ty - 1, tz)) {
                    -1.0
                } else {
                    let r = self.dispense_fallback(x, y, z, item);
                    self.dispense_events(x, y, z, 1000, f);
                    return r;
                };
                let mut cart = self.new_minecart(variant, cx, cy + off, cz);
                if crate::anvil::has_custom_hover_name(&item) {
                    if let Entity::Minecart(m) = &mut cart {
                        m.custom_name = crate::anvil::custom_hover_name(&item);
                    }
                }
                self.add_entity(cart);
                item.size -= 1;
                self.dispense_events(x, y, z, 1000, f);
                item
            }
            298..=317 => {
                let slot = equipment_slot(item.id);
                let area = Aabb::new(tx as f64, ty as f64, tz as f64, tx as f64 + 1.0, ty as f64 + 1.0, tz as f64 + 1.0);
                // EntityFilter.CanPickUpItemsFilter: alive, living, the slot empty, a mob that can pick up loot or a player
                let target = self.entities_in_box(None, &area).into_iter().find(|id| match self.entity_map.get(id) {
                    Some(Entity::Player(p)) => !p.base.removed && p.living.health > 0.0 && p.inventory.armor[slot - 1].is_none(),
                    Some(Entity::PathMob(m)) => m.living.is_alive(&m.base) && m.living.equipment[slot].is_none() && m.living.pickup_loot,
                    Some(Entity::Bat(b)) => b.living.is_alive(&b.base) && b.living.equipment[slot].is_none() && b.living.pickup_loot,
                    _ => false,
                });
                let r = match target {
                    Some(id) => {
                        let mut one = item.copy();
                        one.size = 1;
                        match self.entity_map.get_mut(&id) {
                            Some(Entity::Player(p)) => p.inventory.armor[slot - 1] = Some(one),
                            Some(Entity::PathMob(m)) => {
                                m.living.equipment[slot] = Some(one);
                                m.living.drop_chances[slot] = 2.0;
                            }
                            Some(Entity::Bat(b)) => {
                                b.living.equipment[slot] = Some(one);
                                b.living.drop_chances[slot] = 2.0;
                            }
                            _ => unreachable!(),
                        }
                        item.size -= 1;
                        item
                    }
                    None => self.dispense_default(x, y, z, item),
                };
                self.dispense_events(x, y, z, 1000, f);
                r
            }
            _ => self.dispense_fallback(x, y, z, item),
        }
    }

    /// `ItemStack.takeDamage(amount, World.random)` of a damageable item: Unbreaking (34) ignores points by chance
    /// (`UnbreakingEnchantment.shouldReduceDamage`); true when the stack's damage went past its maximum.
    fn stack_take_damage(&mut self, st: &mut ItemStack, amount: i32) -> bool {
        let props = crate::item::by_id(st.id).expect("a registered item");
        if !(props.max_damage > 0 && !props.has_custom_data) {
            return false;
        }
        let mut amount = amount;
        if amount > 0 {
            let level = super::monsters::ench_level(Some(&*st), 34);
            let mut reduced = 0;
            let mut n = 0;
            while level > 0 && n < amount {
                let skip = super::mining::armor_item(st.id).is_some() && self.random.next_float() < 0.6f32;
                if !skip && self.random.next_int_bounded(level + 1) > 0 {
                    reduced += 1;
                }
                n += 1;
            }
            amount -= reduced;
            if amount <= 0 {
                return false;
            }
        }
        st.metadata += amount;
        st.metadata > props.max_damage
    }

    /// `PotionEntity` dispensed (`new PotionEntity(world, x, y, z, item.copy())`): aimed like the other projectiles with
    /// the force 1.1F * 1.25F and the variation 6.0F * 0.5F.
    fn dispense_thrown_potion(&mut self, x: i32, y: i32, z: i32, item: &mut ItemStack, meta: i32) {
        let f = self.dispense_dir(x, y, z);
        let px = x as f64 + 0.5 + 0.7 * DX[f] as f64;
        let py = y as f64 + 0.5 + 0.7 * DY[f] as f64;
        let pz = z as f64 + 0.5 + 0.7 * DZ[f] as f64;
        let mut t = ThrownEntity::new(ThrownKind::Potion, px, py, pz, self.entity_randoms);
        t.potion = meta;
        // (item.copy(), before the dispenser takes its one)
        t.potion_count = item.size;
        t.potion_nbt = item.nbt.clone();
        t.dispense(DX[f] as f64, (DY[f] as f32 + 0.1f32) as f64, DZ[f] as f64, 1.1f32 * 1.25f32, 6.0f32 * 0.5f32);
        self.add_entity(Entity::Thrown(t));
        item.size -= 1;
    }
}
