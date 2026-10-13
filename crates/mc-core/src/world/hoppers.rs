//! Hoppers and the inventories they move items between, bug-for-bug: `HopperBlock` (`onAdded` / `neighborChanged`:
//! enabled unless powered, `onRemoved`, collisions), `HopperBlockEntity.tick` (`transferItems`: push one item into the
//! inventory it faces, pull one from the inventory above or pick up an item entity there), and the `Inventory`
//! operations of the containers involved: chests (a double chest in `DoubleInventory`'s slot order), dispensers,
//! droppers, furnaces (`SidedInventory`: slots by side) and hoppers, each with its own `setItem` / `removeItem` /
//! `markDirty` behaviour.
//!
//! Also the world's ticking block-entity list (`World.blockEntities`, insertion order) for the non-moving block
//! entities: see [`World::be_list`].
//!
//! Dispensers and droppers firing are here too (they share the inventory code).
//!
//! Not ported (panics): brewing stands as hopper targets or sources, minecarts (inventory entities), hopper facings 6
//! and 7 (vanilla's `Directions` arrays have 6 entries).

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::Entity;
use crate::item::ItemStack;

/// `Directions.X_OFFSET`, `Y_OFFSET`, `Z_OFFSET`, `OPPOSITE` (down, up, north, south, west, east).
const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
const OPPOSITE: [i32; 6] = [1, 0, 3, 2, 5, 4];
/// `Direction` offsets by id (the same as `Directions`; `byId` wraps 6 and 7 to 0 and 1).
const DIR_X: [i32; 6] = DX;
const DIR_Y: [i32; 6] = DY;
const DIR_Z: [i32; 6] = DZ;

/// An `Inventory`: the container blocks it is made of, in slot order (one, or a double chest's halves).
type Inv = Vec<(i32, i32, i32)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Chest,
    Dispenser,
    Furnace,
    Hopper,
}

impl World {
    // ---- the block-entity list

    /// `World.setBlockEntity` (not while ticking) for a stored non-moving block entity: the new object joins the end of
    /// the list (a replaced one is marked removed and leaves its place on the next tick: the position moves to the end).
    pub(super) fn be_list_add(&mut self, x: i32, y: i32, z: i32) {
        self.be_list.retain(|&p| p != (x, y, z));
        self.be_list.push((x, y, z));
    }

    /// `removeBlockEntity` / `removeBlockEntityAt`: the entry leaves the list.
    pub(super) fn be_list_remove(&mut self, x: i32, y: i32, z: i32) {
        self.be_list.retain(|&p| p != (x, y, z));
    }

    /// The non-moving part of `World.tickEntities`' block-entity loop, in list order: furnaces and hoppers do work,
    /// the other kinds nothing here (checked in `check_block_entity_ticks`). Entries added during the loop wait for the
    /// next tick (vanilla's pending list).
    pub(super) fn tick_be_list(&mut self) {
        let list = self.be_list.clone();
        for (x, y, z) in list {
            if !self.is_chunk_loaded_at(x >> 4, z >> 4) {
                continue;
            }
            let key = crate::chunk::BlockPos { x: x & 15, y, z: z & 15 };
            let kind = match self.chunk_at(x >> 4, z >> 4).block_entities.get(&key) {
                Some(BlockEntity::Furnace(_)) => 1,
                Some(BlockEntity::Hopper(_)) => 2,
                Some(BlockEntity::DaylightDetector) => 3,
                Some(BlockEntity::Chest(_)) => 4,
                Some(BlockEntity::BrewingStand(_)) => 5,
                Some(BlockEntity::EnderChest(_)) => 6,
                Some(BlockEntity::Beacon { .. }) => 7,
                _ => 0,
            };
            match kind {
                1 => self.furnace_tick(x, y, z),
                2 => self.hopper_tick(x, y, z),
                3 => self.daylight_tick(x, y, z),
                // ChestBlockEntity.tick: updateShape (the four neighbours are read - an unloaded chunk is loaded by
                // that - and a chest of the same type next to it is looked up), the viewers, the lid
                4 => self.chest_tick(x, y, z),
                5 => self.brewing_tick(x, y, z),
                6 => self.ender_chest_tick(x, y, z),
                7 => self.beacon_tick(x, y, z),
                _ => {}
            }
        }
    }

    // ---- HopperBlock

    /// `HopperBlock.updateEnabled` (`onAdded`, `neighborChanged`): metadata bit 8 set while powered (flags 4).
    pub(super) fn hopper_update_enabled(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let facing = m & 7;
        let unpowered = !self.has_neighbor_signal(x, y, z);
        let enabled = m & 8 != 8;
        if unpowered != enabled {
            self.set_block_metadata(x, y, z, facing | if unpowered { 0 } else { 8 }, 4);
        }
    }

    /// `HopperBlock.addCollisions`: the bowl (5/8 high) and four 1/8 walls, each added if it meets the box; the bounds
    /// are left a full cube.
    pub(super) fn hopper_collisions(&mut self, x: i32, y: i32, z: i32, b: &crate::entity::Aabb, out: &mut Vec<crate::entity::Aabb>) {
        let w = 0.125f32;
        let boxes: [[f32; 6]; 5] = [
            [0.0, 0.0, 0.0, 1.0, 0.625, 1.0],
            [0.0, 0.0, 0.0, w, 1.0, 1.0],
            [0.0, 0.0, 0.0, 1.0, 1.0, w],
            [1.0 - w, 0.0, 0.0, 1.0, 1.0, 1.0],
            [0.0, 0.0, 1.0 - w, 1.0, 1.0, 1.0],
        ];
        for s in boxes {
            let c = crate::entity::Aabb::new(
                x as f64 + s[0] as f64,
                y as f64 + s[1] as f64,
                z as f64 + s[2] as f64,
                x as f64 + s[3] as f64,
                y as f64 + s[4] as f64,
                z as f64 + s[5] as f64,
            );
            if b.intersects(&c) {
                out.push(c);
            }
        }
        self.block_bounds.insert(154, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    // ---- inventories

    /// The slots of the dispenser, dropper or hopper at a block (for a menu over it).
    pub fn simple_container_contents(&mut self, x: i32, y: i32, z: i32) -> Option<Vec<Option<ItemStack>>> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => Some(d.inventory.clone()),
            Some(BlockEntity::Hopper(h)) => Some(h.inventory.clone()),
            _ => None,
        }
    }

    /// Puts the slots of a dispenser, dropper or hopper back after a menu worked on them (`setItem` caps at 64); a
    /// container whose slots changed is marked dirty (`BlockEntity.markDirty`: the comparators around).
    pub fn simple_container_store(&mut self, x: i32, y: i32, z: i32, items: &[Option<ItemStack>]) {
        let new: Vec<Option<ItemStack>> = items.iter().map(|s| s.clone().map(|mut s| { if s.size > 64 { s.size = 64; } s })).collect();
        let slots = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => &mut d.inventory,
            Some(BlockEntity::Hopper(h)) => &mut h.inventory,
            _ => return,
        };
        let differs = slots.iter().zip(&new).any(|(a, b)| match (a, b) {
            (None, None) => false,
            (Some(a), Some(b)) => a.id != b.id || a.size != b.size || a.metadata != b.metadata,
            _ => true,
        });
        *slots = new;
        if differs {
            self.inv_mark_dirty(&vec![(x, y, z)]);
        }
    }

    fn inv_kind(&mut self, p: (i32, i32, i32)) -> Kind {
        match self.get_block_entity(p.0, p.1, p.2) {
            Some(BlockEntity::Chest(_)) => Kind::Chest,
            Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_)) => Kind::Dispenser,
            Some(BlockEntity::Furnace(_)) => Kind::Furnace,
            Some(BlockEntity::Hopper(_)) => Kind::Hopper,
            Some(BlockEntity::BrewingStand(_)) => panic!("a brewing stand as a hopper's inventory is not ported"),
            other => panic!("not an inventory: {other:?}"),
        }
    }

    fn slots_mut(&mut self, p: (i32, i32, i32)) -> &mut Vec<Option<ItemStack>> {
        match self.get_block_entity(p.0, p.1, p.2) {
            Some(BlockEntity::Chest(c)) => &mut c.inventory,
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => &mut d.inventory,
            Some(BlockEntity::Furnace(f)) => &mut f.inventory,
            Some(BlockEntity::Hopper(h)) => &mut h.inventory,
            other => panic!("not an inventory: {other:?}"),
        }
    }

    fn inv_size(&mut self, inv: &Inv) -> usize {
        let mut n = 0;
        for &p in inv {
            n += self.slots_mut(p).len();
        }
        n
    }

    /// `DoubleInventory`'s slot mapping: the half holding a slot and the slot within it.
    fn inv_locate(&mut self, inv: &Inv, slot: usize) -> ((i32, i32, i32), usize) {
        let mut s = slot;
        for (i, &p) in inv.iter().enumerate() {
            let n = self.slots_mut(p).len();
            if s < n || i == inv.len() - 1 {
                return (p, s);
            }
            s -= n;
        }
        unreachable!("empty inventory")
    }

    fn inv_get(&mut self, inv: &Inv, slot: usize) -> Option<ItemStack> {
        let (p, s) = self.inv_locate(inv, slot);
        self.slots_mut(p)[s].clone()
    }

    /// `BlockEntity.markDirty` of each half (`DoubleInventory.markDirty`: first, then second): the comparators around.
    fn inv_mark_dirty(&mut self, inv: &Inv) {
        for &(x, y, z) in inv {
            let id = self.get_block(x, y, z);
            if block::by_id(id).is_some() {
                self.update_neighbor_comparators(x, y, z, id);
            }
        }
    }

    /// `setItem`: the size is cut to 64; chests and dispensers then `markDirty` (furnaces and hoppers do not).
    fn inv_set(&mut self, inv: &Inv, slot: usize, item: Option<ItemStack>) {
        let (p, s) = self.inv_locate(inv, slot);
        let kind = self.inv_kind(p);
        let mut item = item;
        if let Some(i) = &mut item {
            if i.size > 64 {
                i.size = 64;
            }
        }
        self.slots_mut(p)[s] = item;
        if matches!(kind, Kind::Chest | Kind::Dispenser) {
            self.inv_mark_dirty(&vec![p]);
        }
    }

    /// `removeItem(slot, amount)`: the whole stack if it is not bigger, else a split; chests and dispensers `markDirty`.
    fn inv_remove(&mut self, inv: &Inv, slot: usize, amount: i32) -> Option<ItemStack> {
        let (p, s) = self.inv_locate(inv, slot);
        let kind = self.inv_kind(p);
        let slots = self.slots_mut(p);
        let out = match &mut slots[s] {
            None => return None,
            Some(st) if st.size <= amount => slots[s].take(),
            Some(st) => {
                let mut part = st.copy();
                part.size = amount;
                st.size -= amount;
                if st.size == 0 {
                    slots[s] = None;
                }
                Some(part)
            }
        };
        if matches!(kind, Kind::Chest | Kind::Dispenser) {
            self.inv_mark_dirty(&vec![p]);
        }
        out
    }

    /// `instanceof SidedInventory`: a furnace (brewing stands are refused).
    fn inv_sided(&mut self, inv: &Inv) -> bool {
        inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Furnace
    }

    /// `FurnaceBlockEntity.getSlots(side)`.
    fn furnace_slots(side: i32) -> Vec<usize> {
        match side {
            0 => vec![2, 1],
            1 => vec![0],
            _ => vec![1],
        }
    }

    /// `isItemAllowed(slot, item)`: a furnace takes nothing into its output and only fuel into slot 1.
    fn inv_item_allowed(&mut self, inv: &Inv, slot: usize, item: &ItemStack) -> bool {
        if self.inv_sided(inv) {
            match slot {
                2 => false,
                1 => Self::furnace_fuel_time(&Some(item.clone())) > 0,
                _ => true,
            }
        } else {
            true
        }
    }

    /// `HopperBlockEntity.canPushItem`.
    fn can_push(&mut self, inv: &Inv, item: &ItemStack, slot: usize) -> bool {
        // FurnaceBlockEntity.canPushItem = isItemAllowed
        self.inv_item_allowed(inv, slot, item)
    }

    /// `HopperBlockEntity.canPullItem`: from a furnace's bottom, the fuel slot only gives up empty buckets.
    fn can_pull(&mut self, inv: &Inv, item: &ItemStack, slot: usize, face: i32) -> bool {
        if self.inv_sided(inv) { face != 0 || slot != 1 || item.id == 325 } else { true }
    }

    /// `HopperBlockEntity.canMergeItems`.
    fn can_merge(a: &ItemStack, b: &ItemStack) -> bool {
        if a.id != b.id || a.metadata != b.metadata {
            return false;
        }
        if a.size > a.max_size() {
            return false;
        }
        // ItemStack.matchesNbt
        match (&a.nbt, &b.nbt) {
            (None, None) => true,
            (None, Some(_)) => false,
            _ => panic!("comparing item tags (matchesNbt) is not ported"),
        }
    }

    /// The private `pushItem(inventory, item, slot, side)`: into an empty slot, or merged into an equal stack; on
    /// success a hopper target gets cooldown 8 and `markDirty` twice, others once.
    fn push_slot(&mut self, inv: &Inv, mut item: ItemStack, slot: usize) -> Option<ItemStack> {
        if !self.can_push(inv, &item, slot) {
            return Some(item);
        }
        let current = self.inv_get(inv, slot);
        let mut moved = false;
        let mut rest = Some(item.clone());
        match current {
            None => {
                self.inv_set(inv, slot, Some(item));
                rest = None;
                moved = true;
            }
            Some(cur) if Self::can_merge(&cur, &item) => {
                let space = item.max_size() - cur.size;
                let n = item.size.min(space);
                item.size -= n;
                let (p, s) = self.inv_locate(inv, slot);
                if let Some(st) = &mut self.slots_mut(p)[s] {
                    st.size += n;
                }
                moved = n > 0;
                rest = Some(item);
            }
            Some(_) => {}
        }
        if moved {
            if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Hopper {
                let (x, y, z) = inv[0];
                if let Some(BlockEntity::Hopper(h)) = self.get_block_entity(x, y, z) {
                    h.transfer_cooldown = 8;
                }
                self.inv_mark_dirty(inv);
            }
            self.inv_mark_dirty(inv);
        }
        rest
    }

    /// The public `pushItem(inventory, item, side)`: slot by slot (a furnace's slots for the side when side > -1) until
    /// nothing is left; an empty rest is null.
    fn push_into(&mut self, inv: &Inv, item: Option<ItemStack>, side: i32) -> Option<ItemStack> {
        let mut item = item;
        let slots: Vec<usize> =
            if self.inv_sided(inv) && side > -1 { Self::furnace_slots(side) } else { (0..self.inv_size(inv)).collect() };
        for s in slots {
            match &item {
                Some(i) if i.size > 0 => {}
                _ => break,
            }
            item = self.push_slot(inv, item.take().expect("item"), s);
        }
        if item.as_ref().is_some_and(|i| i.size == 0) {
            item = None;
        }
        item
    }

    /// `HopperBlockEntity.getInventoryAt`: the block entity there if it is an inventory (a chest as its block's
    /// `getInventory`, which may be none), else an inventory entity (minecarts: none exist here).
    fn inventory_at(&mut self, x: i32, y: i32, z: i32) -> Option<Inv> {
        let kind = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(_)) => 1,
            Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_)) | Some(BlockEntity::Furnace(_)) | Some(BlockEntity::Hopper(_)) => 2,
            Some(BlockEntity::BrewingStand(_)) => panic!("a brewing stand as a hopper's inventory is not ported"),
            _ => 0,
        };
        match kind {
            1 => {
                let id = self.get_block(x, y, z);
                if id == 54 || id == 146 { self.chest_halves(id, x, y, z) } else { Some(vec![(x, y, z)]) }
            }
            2 => Some(vec![(x, y, z)]),
            _ => None,
        }
    }


    // ---- dispensers and droppers firing

    /// `DispenserBlockEntity.pickNonEmptySlot`: reservoir sampling over the used slots with the block entity's own
    /// Random (`new Random()` in vanilla: the oracle pins it, see `DispenserBlockEntity::random`).
    fn dispenser_pick_slot(&mut self, x: i32, y: i32, z: i32) -> i32 {
        // live play: the block entity's own `new Random()`, made on first use
        if let Some(seed) = self.next_live_seed() {
            if let Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) = self.get_block_entity(x, y, z) {
                if d.random.is_none() {
                    d.random = Some(mc_jvm::JavaRandom::new(seed));
                }
            }
        }
        let d = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => d,
            other => panic!("ClassCastException: not a dispenser ({other:?})"),
        };
        let r = d.random.as_ref().expect("a dispenser's unseeded Random (not pinned) is not reproducible");
        let mut pick = -1;
        let mut n = 1;
        for (i, s) in d.inventory.iter().enumerate() {
            if s.is_some() {
                let k = r.next_int_bounded(n);
                n += 1;
                if k == 0 {
                    pick = i as i32;
                }
            }
        }
        pick
    }

    /// `DispenseItemBehavior.dispenseItem` + `spawnItem(world, item, 6, facing, pos)`: one item flies out of the face
    /// (World.random: a speed and three Gaussians); returns the rest of the stack.
    fn dispense_default(&mut self, x: i32, y: i32, z: i32, mut item: ItemStack) -> ItemStack {
        let f = (self.get_block_metadata(x, y, z) & 7) % 6; // Direction.byId(id % 6)
        let (ox, oy, oz) = (DIR_X[f as usize], DIR_Y[f as usize], DIR_Z[f as usize]);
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

    /// The behaviour of `DispenserBlock.BEHAVIORS` for an item: the default (drop it), TNT (a primed TNT in front), flint
    /// and steel (fire in front, or a TNT there primed); the others are refused.
    fn dispense_behaviour(&mut self, x: i32, y: i32, z: i32, mut item: ItemStack) -> ItemStack {
        let f = ((self.get_block_metadata(x, y, z) & 7) % 6) as usize;
        let (tx, ty, tz) = (x + DIR_X[f], y + DIR_Y[f], z + DIR_Z[f]);
        match item.id {
            46 => {
                let t = crate::entity::PrimedTntEntity::new(
                    (tx as f32 + 0.5f32) as f64,
                    (ty as f32 + 0.5f32) as f64,
                    (tz as f32 + 0.5f32) as f64,
                );
                self.add_entity(Entity::PrimedTnt(t));
                item.size -= 1;
                item
            }
            259 => {
                if self.get_block(tx, ty, tz) == 0 {
                    self.set_block_with_metadata(tx, ty, tz, 51, 0, 3);
                    // ItemStack.takeDamage(1, World.random): no Unbreaking without a tag, so no draw
                    assert!(item.nbt.is_none(), "dispensing an enchanted flint and steel is not ported");
                    item.metadata += 1;
                    if item.metadata > item.max_damage() {
                        item.size = 0;
                    }
                } else if self.get_block(tx, ty, tz) == 46 {
                    self.tnt_ignite(tx, ty, tz);
                    self.set_block_with_metadata(tx, ty, tz, 0, 0, 3);
                }
                item
            }
            // DyeItem: bone meal fertilises the block in front; other dyes are dropped
            351 if item.metadata == 15 => {
                self.fertilize(&mut item, tx, ty, tz);
                item
            }
            351 => self.dispense_default(x, y, z, item),
            332 => {
                self.dispense_thrown(crate::entity::ThrownKind::Snowball, x, y, z, &mut item);
                item
            }
            344 => {
                self.dispense_thrown(crate::entity::ThrownKind::Egg, x, y, z, &mut item);
                item
            }
            262 => {
                self.dispense_arrow(x, y, z, &mut item);
                item
            }
            384 | 373 | 383 | 401 | 385 | 333 | 325 | 326 | 327 | 298..=317 | 328 | 342 | 343 | 407
            | 408 => panic!("dispensing item {} is not ported", item.id),
            _ => self.dispense_default(x, y, z, item),
        }
    }

    /// `DispenserBlock.tick` -> `dispense` / `DropperBlock.dispense`. A dropper pushes one item into an inventory in
    /// front (`HopperBlockEntity.pushItem` with the opposite side) or else drops it as the default behaviour does.
    pub(super) fn dispenser_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if !matches!(self.get_block_entity(x, y, z), Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_))) {
            return;
        }
        let slot = self.dispenser_pick_slot(x, y, z);
        if slot < 0 {
            return; // doEvent(1001): a click
        }
        let me: Inv = vec![(x, y, z)];
        let stack = self.inv_get(&me, slot as usize).expect("picked slot");
        let rest = if id == 158 {
            let f = self.get_block_metadata(x, y, z) & 7;
            assert!(f < 6, "a dropper facing {f} (ArrayIndexOutOfBoundsException) is not ported");
            let f = f as usize;
            match self.inventory_at(x + DX[f], y + DY[f], z + DZ[f]) {
                Some(target) => {
                    let mut one = stack.copy();
                    one.size = 1;
                    let left = self.push_into(&target, Some(one), OPPOSITE[f]);
                    let mut keep = stack.copy();
                    if left.is_none() {
                        keep.size -= 1;
                        if keep.size == 0 { None } else { Some(keep) }
                    } else {
                        Some(keep)
                    }
                }
                None => {
                    let r = self.dispense_default(x, y, z, stack);
                    if r.size == 0 { None } else { Some(r) }
                }
            }
        } else {
            let r = self.dispense_behaviour(x, y, z, stack);
            if r.size == 0 { None } else { Some(r) }
        };
        self.inv_set(&me, slot as usize, rest);
    }


    /// `DyeItem.fertilize(stack, world, x, y, z)` (bone meal): saplings (45%: `tryGrow`), mushrooms (40%: a huge mushroom
    /// of their colour, notifying), stems and crops (`+ nextInt(2, 5)`, at most 7), cocoa (one stage), grass (128 tries
    /// of tall grass / flowers around, with the static `Item.random`). Returns whether it was used; the stack shrinks.
    pub fn fertilize(&mut self, stack: &mut ItemStack, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        match id {
            6 => {
                if (self.random.next_float() as f64) < 0.45 {
                    // SaplingBlock.tryGrow: the first time only the 8 bit (flags 4)
                    let m = self.get_block_metadata(x, y, z);
                    if m & 8 == 0 {
                        self.set_block_metadata(x, y, z, m | 8, 4);
                    } else {
                        let was = self.feature_notify;
                        self.feature_notify = true;
                        self.sapling_grow(x, y, z);
                        self.feature_notify = was;
                    }
                }
                stack.size -= 1;
                true
            }
            39 | 40 => {
                if (self.random.next_float() as f64) < 0.4 {
                    // MushroomPlantBlock.grow: removed, a huge mushroom (new HugeMushroomFeature(variant): notifying), or put back
                    let m = self.get_block_metadata(x, y, z);
                    self.set_block_with_metadata(x, y, z, 0, 0, 3);
                    let random = self.random.clone();
                    let was = self.feature_notify;
                    self.feature_notify = true;
                    let ok = crate::tree::HugeMushroomFeature.place_variant(self, &random, if id == 39 { 0 } else { 1 }, x, y, z);
                    self.feature_notify = was;
                    if !ok {
                        self.set_block_with_metadata(x, y, z, id, m, 3);
                    }
                }
                stack.size -= 1;
                true
            }
            104 | 105 | 59 | 141 | 142 => {
                let m = self.get_block_metadata(x, y, z);
                if m == 7 {
                    return false;
                }
                // StemBlock.grow / WheatBlock.growFully: + MathHelper.nextInt(random, 2, 5)
                let n = (m + self.random.next_int_bounded(4) + 2).min(7);
                self.set_block_metadata(x, y, z, n, 2);
                stack.size -= 1;
                true
            }
            127 => {
                let m = self.get_block_metadata(x, y, z);
                let stage = (m & 12) >> 2;
                if stage >= 2 {
                    return false;
                }
                self.set_block_metadata(x, y, z, ((stage + 1) << 2) | (m & 3), 2);
                stack.size -= 1;
                true
            }
            2 => {
                stack.size -= 1;
                // the one static Random: taken out while used (a clone would restart its sequence) and put back after
                let r = self.item_random.take().expect("Item.random (unseeded, static) is not pinned");
                'tries: for i in 0..128 {
                    let (mut bx, mut by, mut bz) = (x, y + 1, z);
                    for _ in 0..i / 16 {
                        bx += r.next_int_bounded(3) - 1;
                        by += (r.next_int_bounded(3) - 1) * r.next_int_bounded(3) / 2;
                        bz += r.next_int_bounded(3) - 1;
                        if self.get_block(bx, by - 1, bz) != 2 || self.is_solid_block(bx, by, bz) {
                            continue 'tries;
                        }
                    }
                    if self.get_block(bx, by, bz) == 0 {
                        if r.next_int_bounded(10) != 0 {
                            if crate::block_logic::can_survive(self, 31, bx, by, bz) {
                                self.set_block_with_metadata(bx, by, bz, 31, 1, 3);
                            }
                        } else if r.next_int_bounded(3) != 0 {
                            if crate::block_logic::can_survive(self, 37, bx, by, bz) {
                                self.set_block_with_metadata(bx, by, bz, 37, 0, 3);
                            }
                        } else if crate::block_logic::can_survive(self, 38, bx, by, bz) {
                            self.set_block_with_metadata(bx, by, bz, 38, 0, 3);
                        }
                    }
                }
                self.item_random = Some(r);
                true
            }
            _ => false,
        }
    }

    // ---- HopperBlockEntity

    /// `HopperBlockEntity.tick`: the cooldown counts down; when it is over, `transferItems`.
    pub(super) fn hopper_tick(&mut self, x: i32, y: i32, z: i32) {
        let cooldown = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Hopper(h)) => {
                h.transfer_cooldown -= 1;
                h.transfer_cooldown
            }
            _ => return,
        };
        if cooldown <= 0 {
            if let Some(BlockEntity::Hopper(h)) = self.get_block_entity(x, y, z) {
                h.transfer_cooldown = 0;
            }
            self.hopper_transfer(x, y, z);
        }
    }

    /// `transferItems`: if enabled, push then pull (both always tried); on either, cooldown 8 and `markDirty`.
    fn hopper_transfer(&mut self, x: i32, y: i32, z: i32) -> bool {
        let cooldown = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Hopper(h)) => h.transfer_cooldown,
            _ => return false,
        };
        let m = self.get_block_metadata(x, y, z);
        if cooldown > 0 || m & 8 == 8 {
            return false;
        }
        let pushed = self.hopper_push(x, y, z);
        let pulled = self.hopper_pull(x, y, z);
        if pushed || pulled {
            if let Some(BlockEntity::Hopper(h)) = self.get_block_entity(x, y, z) {
                h.transfer_cooldown = 8;
            }
            self.inv_mark_dirty(&vec![(x, y, z)]);
            return true;
        }
        false
    }

    /// The private `pushItem()`: one item of the first stack that fits goes into the inventory the hopper faces.
    fn hopper_push(&mut self, x: i32, y: i32, z: i32) -> bool {
        let facing = self.get_block_metadata(x, y, z) & 7;
        assert!(facing < 6, "a hopper facing {facing} (ArrayIndexOutOfBoundsException) is not ported");
        let f = facing as usize;
        let Some(target) = self.inventory_at(x + DX[f], y + DY[f], z + DZ[f]) else { return false };
        let me: Inv = vec![(x, y, z)];
        for slot in 0..5 {
            let Some(stack) = self.inv_get(&me, slot) else { continue };
            let copy = stack.copy();
            let one = self.inv_remove(&me, slot, 1);
            let rest = self.push_into(&target, one, OPPOSITE[f]);
            if rest.as_ref().is_none_or(|r| r.size == 0) {
                self.inv_mark_dirty(&target);
                return true;
            }
            self.inv_set(&me, slot, Some(copy));
        }
        false
    }

    /// `pullItem(hopper)`: one item from the inventory above (from below its slots: a furnace's for side 0), else
    /// the first live item entity in the block above.
    fn hopper_pull(&mut self, x: i32, y: i32, z: i32) -> bool {
        let me: Inv = vec![(x, y, z)];
        if let Some(src) = self.inventory_at(x, y + 1, z) {
            let slots: Vec<usize> = if self.inv_sided(&src) { Self::furnace_slots(0) } else { (0..self.inv_size(&src)).collect() };
            for s in slots {
                if self.hopper_pull_slot(&me, &src, s) {
                    return true;
                }
            }
            return false;
        }
        let b = crate::entity::Aabb::new(x as f64, y as f64 + 1.0, z as f64, x as f64 + 1.0, y as f64 + 2.0, z as f64 + 1.0);
        let found = self.entities_in_box(None, &b).into_iter().find(|id| {
            matches!(self.entity_map.get(id), Some(Entity::Item(i)) if !i.base.removed)
        });
        match found {
            Some(id) => self.hopper_pick_up(&me, id),
            None => false,
        }
    }

    /// `pullItems(hopper, inventory, slot, side 0)`.
    fn hopper_pull_slot(&mut self, me: &Inv, src: &Inv, slot: usize) -> bool {
        let Some(stack) = self.inv_get(src, slot) else { return false };
        if !self.can_pull(src, &stack, slot, 0) {
            return false;
        }
        let copy = stack.copy();
        let one = self.inv_remove(src, slot, 1);
        let rest = self.push_into(me, one, -1);
        if rest.as_ref().is_none_or(|r| r.size == 0) {
            self.inv_mark_dirty(src);
            return true;
        }
        self.inv_set(src, slot, Some(copy));
        false
    }

    /// `pickUpItem(inventory, item)`: the whole stack is offered; what is left stays on the entity, else it is removed.
    fn hopper_pick_up(&mut self, me: &Inv, id: u64) -> bool {
        let stack = match self.entity_map.get(&id) {
            Some(Entity::Item(i)) => i.stack.copy(),
            _ => return false,
        };
        let rest = self.push_into(me, Some(stack), -1);
        match rest {
            Some(r) if r.size != 0 => {
                if let Some(Entity::Item(i)) = self.entity_map.get_mut(&id) {
                    i.stack = r;
                }
                false
            }
            _ => {
                if let Some(Entity::Item(i)) = self.entity_map.get_mut(&id) {
                    i.base.removed = true;
                }
                true
            }
        }
    }
}
