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
//! Chest and hopper minecarts are inventories too (`EntityFilter.INVENTORY`): found by `getInventoryAt` when no block
//! entity there is one, and the hopper minecart's own transfer (`HopperMinecartEntity.transferItems`) is here.
//!
//! Brewing stands (`SidedInventory`) and beacons (one payment slot) are inventories as well.
//!
//! Not ported (panics): hopper facings 6 and 7 (vanilla's `Directions`
//! arrays have 6 entries).

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::Entity;
use crate::item::ItemStack;

/// `Directions.X_OFFSET`, `Y_OFFSET`, `Z_OFFSET`, `OPPOSITE` (down, up, north, south, west, east).
const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
const OPPOSITE: [i32; 6] = [1, 0, 3, 2, 5, 4];

/// An `Inventory`: the container blocks it is made of, in slot order (one, or a double chest's halves).
type Inv = Vec<(i32, i32, i32)>;

/// The `x` of a position that names a minecart's inventory instead of a block (`y`, `z`: the entity id's halves).
const CART_MARK: i32 = i32::MIN;

/// The inventory of the minecart with this world id.
fn cart_inv(id: u64) -> Inv {
    vec![(CART_MARK, (id >> 32) as i32, id as i32)]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Cart,
    Chest,
    Dispenser,
    Furnace,
    Hopper,
    Brewing,
    Beacon,
    /// SPAWN-SONAR: the Sonar's one fuel slot (redstone dust only, any side).
    Sonar,
    /// `bp_jukebox_automation`: a jukebox's one slot (the record).
    Jukebox,
}

impl World {
    // ---- the block-entity list

    /// `World.setBlockEntity` (not while ticking) for a stored non-moving block entity: the new object joins the end of
    /// the list (a replaced one is marked removed and leaves its place on the next tick: the position moves to the end).
    pub(super) fn be_list_add(&mut self, x: i32, y: i32, z: i32) {
        self.be_list.retain(|&p| p != (x, y, z));
        // (WG-D4: a block entity in a band that is not awake does not tick; waking the band lists it)
        // (DEEP-BEACON-2: a client world has no sleeping bands - only the server's sweep wakes them - and its chests, spawners and beacons in the
        // rows outside 0..255 tick as any: the lids under the bedrock never opened)
        if (y as u32) >= 256 && !self.is_multiplayer && !self.band_awake_at(x >> 4, z >> 4, y) {
            return;
        }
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
            // (a moving piston block: it ticks where it stands in the one list, see `World::moving_list_push`)
            if x == i32::MIN {
                let mark = (x, y, z);
                if let Some(m) = self.moving_list.iter().find(|m| Self::moving_mark(m) == mark).cloned() {
                    self.tick_moving_entry(&m);
                }
                continue;
            }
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
                Some(BlockEntity::MobSpawner(_)) => 8,
                Some(BlockEntity::Sonar(_)) => 9,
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
                8 => self.mob_spawner_tick(x, y, z),
                9 => self.sonar_tick(x, y, z),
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
        if p.0 == CART_MARK {
            return Kind::Cart;
        }
        match self.get_block_entity(p.0, p.1, p.2) {
            Some(BlockEntity::Chest(_)) => Kind::Chest,
            Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_)) => Kind::Dispenser,
            Some(BlockEntity::Furnace(_)) => Kind::Furnace,
            Some(BlockEntity::Hopper(_)) => Kind::Hopper,
            Some(BlockEntity::BrewingStand(_)) => Kind::Brewing,
            Some(BlockEntity::Beacon { .. }) => Kind::Beacon,
            Some(BlockEntity::Sonar(_)) => Kind::Sonar,
            Some(BlockEntity::RecordPlayer(_)) => Kind::Jukebox,
            other => panic!("not an inventory: {other:?}"),
        }
    }

    /// The slots of an inventory block entity / minecart (a beacon's single payment slot is no `Vec`: see `slot_mut`).
    fn slots_mut(&mut self, p: (i32, i32, i32)) -> &mut Vec<Option<ItemStack>> {
        if p.0 == CART_MARK {
            let id = ((p.1 as u32 as u64) << 32) | p.2 as u32 as u64;
            return match self.entity_map.get_mut(&id) {
                Some(Entity::Minecart(m)) => &mut m.items,
                other => panic!("not an inventory minecart: {other:?}"),
            };
        }
        match self.get_block_entity(p.0, p.1, p.2) {
            Some(BlockEntity::Chest(c)) => &mut c.inventory,
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => &mut d.inventory,
            Some(BlockEntity::Furnace(f)) => &mut f.inventory,
            Some(BlockEntity::Hopper(h)) => &mut h.inventory,
            Some(BlockEntity::BrewingStand(b)) => &mut b.inventory,
            other => panic!("not an inventory: {other:?}"),
        }
    }

    /// `getSize()` of one container.
    fn slot_count(&mut self, p: (i32, i32, i32)) -> usize {
        if p.0 != CART_MARK && matches!(self.get_block_entity(p.0, p.1, p.2), Some(BlockEntity::Beacon { .. }) | Some(BlockEntity::RecordPlayer(_)) | Some(BlockEntity::Sonar(_))) {
            return 1;
        }
        self.slots_mut(p).len()
    }

    /// One slot of one container (`getItem` / `setItem` storage).
    fn slot_mut(&mut self, p: (i32, i32, i32), s: usize) -> &mut Option<ItemStack> {
        if p.0 != CART_MARK && matches!(self.get_block_entity(p.0, p.1, p.2), Some(BlockEntity::Beacon { .. })) {
            assert!(s == 0, "a beacon has one slot");
            return match self.get_block_entity(p.0, p.1, p.2) {
                Some(BlockEntity::Beacon { inventory, .. }) => inventory,
                _ => unreachable!("checked above"),
            };
        }
        if p.0 != CART_MARK && matches!(self.get_block_entity(p.0, p.1, p.2), Some(BlockEntity::Sonar(_))) {
            assert!(s == 0, "a sonar has one slot");
            return match self.get_block_entity(p.0, p.1, p.2) {
                Some(BlockEntity::Sonar(so)) => &mut so.fuel,
                _ => unreachable!("checked above"),
            };
        }
        if p.0 != CART_MARK && matches!(self.get_block_entity(p.0, p.1, p.2), Some(BlockEntity::RecordPlayer(_))) {
            assert!(s == 0, "a jukebox has one slot");
            return match self.get_block_entity(p.0, p.1, p.2) {
                Some(BlockEntity::RecordPlayer(r)) => r,
                _ => unreachable!("checked above"),
            };
        }
        &mut self.slots_mut(p)[s]
    }

    fn inv_size(&mut self, inv: &Inv) -> usize {
        let mut n = 0;
        for &p in inv {
            n += self.slot_count(p);
        }
        n
    }

    /// `DoubleInventory`'s slot mapping: the half holding a slot and the slot within it.
    fn inv_locate(&mut self, inv: &Inv, slot: usize) -> ((i32, i32, i32), usize) {
        let mut s = slot;
        for (i, &p) in inv.iter().enumerate() {
            let n = self.slot_count(p);
            if s < n || i == inv.len() - 1 {
                return (p, s);
            }
            s -= n;
        }
        unreachable!("empty inventory")
    }

    fn inv_get(&mut self, inv: &Inv, slot: usize) -> Option<ItemStack> {
        let (p, s) = self.inv_locate(inv, slot);
        self.slot_mut(p, s).clone()
    }

    /// `BlockEntity.markDirty` of each half (`DoubleInventory.markDirty`: first, then second): the comparators around.
    fn inv_mark_dirty(&mut self, inv: &Inv) {
        for &(x, y, z) in inv {
            // (a minecart's markDirty does nothing)
            if x == CART_MARK {
                continue;
            }
            self.notify_block_entity_changed(x, z);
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
        if kind == Kind::Jukebox {
            // `bp_jukebox_automation`: a disc into the jukebox starts its song like a player's click; None takes the disc out
            match item {
                Some(disc) => {
                    self.jukebox_insert(p.0, p.1, p.2, &disc);
                }
                None => {
                    self.jukebox_take_record(p.0, p.1, p.2);
                }
            }
            return;
        }
        let mut item = item;
        // (chests, dispensers, furnaces and hoppers cut the size to their max stack size; a brewing stand and a beacon do not)
        if !matches!(kind, Kind::Brewing | Kind::Beacon) {
            if let Some(i) = &mut item {
                if i.size > 64 {
                    i.size = 64;
                }
            }
        }
        *self.slot_mut(p, s) = item;
        if matches!(kind, Kind::Chest | Kind::Dispenser) {
            self.inv_mark_dirty(&vec![p]);
        }
    }

    /// `removeItem(slot, amount)`: the whole stack if it is not bigger, else a split; chests and dispensers `markDirty`.
    fn inv_remove(&mut self, inv: &Inv, slot: usize, amount: i32) -> Option<ItemStack> {
        let (p, s) = self.inv_locate(inv, slot);
        let kind = self.inv_kind(p);
        if kind == Kind::Jukebox {
            // (a record stacks to 1: the whole stack comes out)
            return self.jukebox_take_record(p.0, p.1, p.2);
        }
        let slot = self.slot_mut(p, s);
        let out = match slot {
            None => return None,
            // BrewingStandBlockEntity.removeItem: the whole stack, whatever the amount
            Some(_) if kind == Kind::Brewing => slot.take(),
            Some(st) if st.size <= amount => slot.take(),
            Some(st) => {
                let mut part = if kind == Kind::Beacon {
                    // BeaconBlockEntity.removeItem: new ItemStack(id, amount, metadata)
                    ItemStack::new(st.id, amount, st.metadata)
                } else {
                    st.copy()
                };
                part.size = amount;
                st.size -= amount;
                if st.size == 0 {
                    *slot = None;
                }
                Some(part)
            }
        };
        if matches!(kind, Kind::Chest | Kind::Dispenser) {
            self.inv_mark_dirty(&vec![p]);
        }
        out
    }

    /// `instanceof SidedInventory`: a furnace or a brewing stand.
    fn inv_sided(&mut self, inv: &Inv) -> bool {
        inv.len() == 1 && matches!(self.inv_kind(inv[0]), Kind::Furnace | Kind::Brewing)
    }

    /// `SidedInventory.getSlots(side)` of a sided inventory.
    fn sided_slots(&mut self, inv: &Inv, side: i32) -> Vec<usize> {
        if self.inv_kind(inv[0]) == Kind::Brewing {
            // BrewingStandBlockEntity.getSlots: the ingredient slot from above, else the three potion slots
            if side == 1 { vec![3] } else { vec![0, 1, 2] }
        } else {
            Self::furnace_slots(side)
        }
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
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Jukebox {
            // `bp_jukebox_automation` (modern `canPlaceItem`): a disc, into an empty jukebox
            let (x, y, z) = inv[0];
            return slot == 0 && crate::bp_ext::jukebox::is_disc(item.id) && self.get_block_metadata(x, y, z) == 0 && self.inv_get(inv, 0).is_none();
        }
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Brewing {
            // BrewingStandBlockEntity.isItemAllowed
            return if slot == 3 { crate::potion::is_potion_ingredient(item.id) } else { item.id == 373 || item.id == 374 };
        }
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Sonar {
            // SPAWN-SONAR: redstone dust only, while the switch is on, up to a full stack
            return crate::sonar::active() && item.id == crate::sonar::REDSTONE && self.inv_get(inv, 0).is_none_or(|s| s.size < crate::sonar::FUEL_MAX);
        }
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Beacon {
            // BeaconBlockEntity.isItemAllowed: emerald, diamond, gold ingot, iron ingot
            return matches!(item.id, 388 | 264 | 266 | 265);
        }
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
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Sonar {
            // SPAWN-SONAR: the fuel stays in (a hopper under a sonar does not empty it)
            return false;
        }
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Jukebox {
            // `bp_jukebox_automation` (modern `canTakeItem`): not while its song is running
            let (x, y, z) = inv[0];
            return !self.jukebox_is_playing(x, y, z);
        }
        if inv.len() == 1 && self.inv_kind(inv[0]) == Kind::Furnace { face != 0 || slot != 1 || item.id == 325 } else { true }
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
        super::monsters::nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())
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
                if let Some(st) = self.slot_mut(p, s) {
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
            if self.inv_sided(inv) && side > -1 { self.sided_slots(inv, side) } else { (0..self.inv_size(inv)).collect() };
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

    /// `HopperBlockEntity.getInventoryAt` at a block.
    fn inventory_at(&mut self, x: i32, y: i32, z: i32) -> Option<Inv> {
        self.inventory_at_d(x as f64, y as f64, z as f64)
    }

    /// `HopperBlockEntity.getInventoryAt(world, x, y, z)`: the block entity there if it is an inventory (a chest as its
    /// block's `getInventory`, which may be none), else an inventory minecart in the unit box from the position (a random
    /// one of them, drawn with `World.random`).
    fn inventory_at_d(&mut self, x: f64, y: f64, z: f64) -> Option<Inv> {
        let (bx, by, bz) = (crate::math_helper::floor_d(x), crate::math_helper::floor_d(y), crate::math_helper::floor_d(z));
        let jukebox_auto = self.jukebox_auto_on();
        let kind = match self.get_block_entity(bx, by, bz) {
            Some(BlockEntity::Chest(_)) => 1,
            Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_)) | Some(BlockEntity::Furnace(_)) | Some(BlockEntity::Hopper(_)) => 2,
            Some(BlockEntity::BrewingStand(_)) | Some(BlockEntity::Beacon { .. }) | Some(BlockEntity::Sonar(_)) => 2,
            // `bp_jukebox_automation`: the jukebox is an inventory of one slot
            Some(BlockEntity::RecordPlayer(_)) if jukebox_auto => 2,
            _ => 0,
        };
        let found = match kind {
            1 => {
                let id = self.get_block(bx, by, bz);
                if id == 54 || id == 146 { self.chest_halves(id, bx, by, bz) } else { Some(vec![(bx, by, bz)]) }
            }
            2 => Some(vec![(bx, by, bz)]),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
        let area = crate::entity::Aabb::new(x, y, z, x + 1.0, y + 1.0, z + 1.0);
        let carts: Vec<u64> = self
            .entities_in_box(None, &area)
            .into_iter()
            .filter(|id| matches!(self.entity_map.get(id), Some(Entity::Minecart(m)) if matches!(m.variant, 1 | 5) && !m.base.removed))
            .collect();
        if carts.is_empty() {
            return None;
        }
        let pick = self.random.next_int_bounded(carts.len() as i32) as usize;
        Some(cart_inv(carts[pick]))
    }

    /// `HopperMinecartEntity.transferItems()` of the cart `m` (a copy being ticked: its slots go into the world's entry
    /// for the moves, which address inventories by place): `HopperBlockEntity.pullItem(this)`, else the first live item
    /// entity within 0.25 of its box is picked up (which does not count as a transfer).
    pub(super) fn hopper_cart_transfer(&mut self, m: &mut crate::entity::MinecartEntity) -> bool {
        let id = m.base.id;
        match self.entity_map.get_mut(&id) {
            Some(Entity::Minecart(e)) => std::mem::swap(&mut e.items, &mut m.items),
            other => panic!("a ticking hopper minecart that is not in the world: {other:?}"),
        }
        let me = cart_inv(id);
        let moved = self.hopper_cart_transfer_in(&me, m.base.x, m.base.y, m.base.z, &m.base.shape);
        match self.entity_map.get_mut(&id) {
            Some(Entity::Minecart(e)) => std::mem::swap(&mut e.items, &mut m.items),
            other => panic!("a ticking hopper minecart that is not in the world: {other:?}"),
        }
        moved
    }

    fn hopper_cart_transfer_in(&mut self, me: &Inv, x: f64, y: f64, z: f64, shape: &crate::entity::Aabb) -> bool {
        if self.hopper_pull_at(me, x, y, z) {
            return true;
        }
        let grown = shape.grown(0.25, 0.0, 0.25);
        let found = self.items_in_box(&grown).into_iter().find(|id| matches!(self.entity_map.get(id), Some(Entity::Item(i)) if !i.base.removed && !i.is_show()));
        if let Some(id) = found {
            self.hopper_pick_up(me, id);
        }
        false
    }

    // ---- dispensers and droppers firing

    /// Sets a dispenser's (or dropper's) own Random, `new Random()` in vanilla, to a recorded seed (the oracle pins it).
    pub fn pin_dispenser_random(&mut self, x: i32, y: i32, z: i32, seed: i64) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => d.random = Some(mc_jvm::JavaRandom::new(seed)),
            other => panic!("ClassCastException: not a dispenser ({other:?})"),
        }
    }

    /// `DispenserBlockEntity.pickNonEmptySlot`: reservoir sampling over the used slots with the block entity's own
    /// Random (`new Random()` in vanilla: the oracle pins it, see `DispenserBlockEntity::random`).
    pub(super) fn dispenser_pick_slot(&mut self, x: i32, y: i32, z: i32) -> i32 {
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

    /// `DispenserBlockEntity.insertItem(stack)`: the first empty slot (or one holding id 0) takes it (`setItem`); its index, or
    /// -1 when none is free.
    pub(super) fn dispenser_insert_item(&mut self, x: i32, y: i32, z: i32, stack: ItemStack) -> i32 {
        let me: Inv = vec![(x, y, z)];
        for i in 0..self.inv_size(&me) {
            let free = match self.inv_get(&me, i) {
                None => true,
                Some(s) => s.id == 0,
            };
            if free {
                self.inv_set(&me, i, Some(stack));
                return i as i32;
            }
        }
        -1
    }

    /// `DispenserBlock.tick` -> `dispense` / `DropperBlock.dispense`. A dropper pushes one item into an inventory in
    /// front (`HopperBlockEntity.pushItem` with the opposite side) or else drops it as the default behaviour does (with its
    /// sound and smoke); an empty dispenser clicks (world event 1001).
    pub(super) fn dispenser_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if !matches!(self.get_block_entity(x, y, z), Some(BlockEntity::Dispenser(_)) | Some(BlockEntity::Dropper(_))) {
            return;
        }
        let slot = self.dispenser_pick_slot(x, y, z);
        if slot < 0 {
            self.do_event(None, 1001, x, y, z, 0);
            return;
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
                    // this.dispenseBehavior.dispense(source, item): the default drop, sound 1000, smoke
                    let r = self.dispense_default(x, y, z, stack);
                    self.do_event(None, 1000, x, y, z, 0);
                    self.do_event(None, 2000, x, y, z, DX[f] + 1 + (DZ[f] + 1) * 3);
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
            // (the client's world: each branch below answers true without the work and without the item - `if (!world.isMultiplayer)`)
            6 if self.is_multiplayer => true,
            39 | 40 if self.is_multiplayer => true,
            104 | 105 | 59 | 141 | 142 if self.is_multiplayer => self.get_block_metadata(x, y, z) != 7,
            127 if self.is_multiplayer => (self.get_block_metadata(x, y, z) & 12) >> 2 < 2,
            2 if self.is_multiplayer => true,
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
        // (a facing past the six - `/setblock hopper 6`, an edited chunk - is an ArrayIndexOutOfBounds of vanilla that ends the tick: such a hopper
        // pushes nowhere)
        if facing >= 6 {
            return false;
        }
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
        self.hopper_pull_at(&me, x as f64, y as f64, z as f64)
    }

    /// `HopperBlockEntity.pullItem(hopper)` for the hopper whose inventory is `me` at the (double) position.
    fn hopper_pull_at(&mut self, me: &Inv, x: f64, y: f64, z: f64) -> bool {
        if let Some(src) = self.inventory_at_d(x, y + 1.0, z) {
            let slots: Vec<usize> = if self.inv_sided(&src) { self.sided_slots(&src, 0) } else { (0..self.inv_size(&src)).collect() };
            for s in slots {
                if self.hopper_pull_slot(me, &src, s) {
                    return true;
                }
            }
            return false;
        }
        // getItem(world, x, y + 1, z): the first live item entity in the unit box
        let b = crate::entity::Aabb::new(x, y + 1.0, z, x + 1.0, y + 2.0, z + 1.0);
        let mut found = self.entities_in_box(None, &b).into_iter().find(|id| {
            matches!(self.entity_map.get(id), Some(Entity::Item(i)) if !i.base.removed && !i.is_show())
        });
        // `bp_hopper_bowl` (modern `getSuckShapes`): the items lying in the bowl (the cavity inside the rim walls, from the floor up) are taken as well
        if found.is_none() && self.hopper_bowl_on() && me.len() == 1 && me[0] == (x as i32, y as i32, z as i32) && self.get_block(x as i32, y as i32, z as i32) == 154 {
            let bowl = crate::entity::Aabb::new(x + 0.125, y + 0.625, z + 0.125, x + 0.875, y + 1.0, z + 0.875);
            found = self.entities_in_box(None, &bowl).into_iter().find(|id| {
                matches!(self.entity_map.get(id), Some(Entity::Item(i)) if !i.base.removed && !i.is_show())
            });
        }
        match found {
            Some(id) => self.hopper_pick_up(me, id),
            None => false,
        }
    }

    /// `pullItems(hopper, inventory, slot, side 0)`.
    fn hopper_pull_slot(&mut self, me: &Inv, src: &Inv, slot: usize) -> bool {
        let Some(stack) = self.inv_get(src, slot) else { return false };
        if !self.can_pull(src, &stack, slot, 0) {
            return false;
        }
        // (a jukebox's disc goes back in with a song start: the hopper must have a free slot before it leaves)
        if src.len() == 1 && self.inv_kind(src[0]) == Kind::Jukebox && !(0..self.inv_size(me)).any(|s| self.inv_get(me, s).is_none()) {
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
                    i.synced_version += 1; // item.setItem(rest)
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
