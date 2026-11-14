//! `ChestBlockEntity` beyond its contents: `updateShape` (the four neighbours and `combineWithNeighbor`), the viewers
//! (`onOpen` / `onClose` with their block events and neighbour updates, the recount every 200 ticks), the lid's
//! animation with its sounds, `doEvent`, and `ChestBlock.getInventory` (a single or double chest, refused under a solid
//! block). Neighbours are kept as positions (the original keeps the block entity objects).

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::Entity;

/// Which chests a chest menu shows, in slot order (`DoubleInventory(first, second)`), and its name.
#[derive(Clone, Debug, PartialEq)]
pub struct ChestInventory {
    pub parts: Vec<(i32, i32, i32)>,
    pub name: &'static str,
    /// `getSize()`: 27 per chest; a client is told any size by a server (`ChestMenu` shows `size / 9` rows).
    pub size: usize,
}

fn is_chest(id: i32) -> bool {
    // (the VOX barrel is a chest's block entity under another block: `vox_barrel`)
    id == 54 || id == 146 || id == crate::bp_ext::vox_blocks::BARREL
}

impl World {
    pub(super) fn chest_entity(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::block_entity::ChestBlockEntity> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(c)) => Some(c),
            _ => None,
        }
    }

    /// `getChestType()` of the chest block entity at (x, y, z): the kind it read from its block the first time it was asked (0 a chest, 1 a
    /// trapped chest; kept from then on), 0 - and not kept - when the block there is not a chest.
    fn chest_type_of(&mut self, x: i32, y: i32, z: i32) -> i32 {
        let cached = match self.chest_entity(x, y, z) {
            Some(c) => c.chest_type,
            None => return 0,
        };
        if cached != -1 {
            return cached;
        }
        let id = self.get_block(x, y, z);
        if !is_chest(id) {
            return 0;
        }
        let kind = (id == 146) as i32;
        if let Some(c) = self.chest_entity(x, y, z) {
            c.chest_type = kind;
        }
        kind
    }

    /// `isChestOfSameType`: a chest block of the given kind (normal or trapped) at (x, y, z).
    fn chest_same_type(&mut self, kind: i32, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        // (the VOX barrel is not a chest to join: only the two chest blocks)
        (id == 54 || id == 146) && (id == 146) as i32 == kind
    }

    /// The four `isChestOfSameType` + `getBlockEntity` lookups of `updateShape` (west, east, north, south).
    fn chest_find_neighbors(&mut self, kind: i32, x: i32, y: i32, z: i32) -> [Option<(i32, i32, i32)>; 4] {
        let offsets = [(-1, 0), (1, 0), (0, -1), (0, 1)];
        let mut found = [None; 4];
        for (k, (dx, dz)) in offsets.iter().enumerate() {
            if self.chest_same_type(kind, x + dx, y, z + dz) && self.chest_entity(x + dx, y, z + dz).is_some() {
                found[k] = Some((x + dx, y, z + dz));
            }
        }
        found
    }

    /// A block entity is stored at (x, y, z) (none is made).
    pub fn has_block_entity_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        !matches!(self.lookup_block_entity(x, y, z), super::pistons::Found::None)
    }

    /// `ChestBlockEntity.updateShape()`.
    pub fn chest_update_shape(&mut self, x: i32, y: i32, z: i32) {
        let Some(c) = self.chest_entity(x, y, z) else { return };
        if c.shape_checked {
            return;
        }
        c.shape_checked = true;
        c.neighbors = [None; 4];
        // west, east, north, south
        let kind = self.chest_type_of(x, y, z);
        let found = self.chest_find_neighbors(kind, x, y, z);
        if let Some(c) = self.chest_entity(x, y, z) {
            c.neighbors = found;
        }
        // each neighbour checks it still pairs with this one: north (0), south (2), east (1), west (3)
        let me = (x, y, z);
        for (k, dir) in [(2usize, 0), (3, 2), (1, 1), (0, 3)] {
            if let Some((nx, ny, nz)) = found[k] {
                self.chest_combine(nx, ny, nz, me, dir, false);
            }
        }
    }

    /// `combineWithNeighbor(chest, dir)` on the chest at (x, y, z): a removed neighbour, or one that is not where this
    /// chest expects it, makes it look at its neighbours again.
    fn chest_combine(&mut self, x: i32, y: i32, z: i32, other: (i32, i32, i32), dir: i32, other_removed: bool) {
        let Some(c) = self.chest_entity(x, y, z) else { return };
        if other_removed {
            c.shape_checked = false;
        } else if c.shape_checked {
            // dir 0: south, 1: west, 2: north, 3: east (the neighbour arrays are west, east, north, south)
            let slot = match dir {
                0 => 3,
                1 => 0,
                2 => 2,
                _ => 1,
            };
            if c.neighbors[slot] != Some(other) {
                c.shape_checked = false;
            }
        }
    }

    /// `ChestBlockEntity.markRemoved()` of the chest that was at (x, y, z) (`chest_type`: its cached kind, -1 if it never read one;
    /// the block entity has left the chunk's map by now): `clearBlockCache` makes its `updateShape` run once more - it looks at the world as
    /// it is now (the chest's own kind is read from the block there if it was never cached: 0 for anything but a chest), finds
    /// the same-kind chests around it (making their block entities if they have none) and tells each it is removed, so they look
    /// at their neighbours again.
    pub(super) fn chest_mark_removed(&mut self, x: i32, y: i32, z: i32, chest_type: i32) {
        let kind = if chest_type != -1 {
            chest_type
        } else {
            let id = self.get_block(x, y, z);
            if is_chest(id) {
                (id == 146) as i32
            } else {
                0
            }
        };
        let found = self.chest_find_neighbors(kind, x, y, z);
        let me = (x, y, z);
        for (k, dir) in [(2usize, 0), (3, 2), (1, 1), (0, 3)] {
            if let Some((nx, ny, nz)) = found[k] {
                self.chest_combine(nx, ny, nz, me, dir, true);
            }
        }
    }

    /// `clearBlockCache()` of the chest at (x, y, z) (`BlockWithBlockEntity` after a change of the block there): the shape is looked at again.
    pub fn chest_clear_block_cache(&mut self, x: i32, y: i32, z: i32) {
        if let Some(c) = self.chest_entity(x, y, z) {
            c.shape_checked = false;
        }
    }

    /// `ChestBlock.neighborChanged`: `clearBlockCache` (the shape is looked at again).
    pub(super) fn chest_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        self.chest_clear_block_cache(x, y, z);
    }

    /// `ChestBlockEntity.tick()`.
    pub(super) fn chest_tick(&mut self, x: i32, y: i32, z: i32) {
        // (a chest that has looked at its shape knows its block: `chest_type` is set; only a barrel, which never does, reads the block here)
        let Some(c) = self.chest_entity(x, y, z) else { return };
        let (known, checked) = (c.chest_type >= 0, c.shape_checked);
        if !known && self.get_block(x, y, z) == crate::bp_ext::vox_blocks::BARREL {
            // the VOX barrel: no lid, no neighbours to join
            self.barrel_tick(x, y, z);
            return;
        }
        if !checked {
            self.chest_update_shape(x, y, z);
        }
        let multiplayer = self.is_multiplayer;
        let Some(c) = self.chest_entity(x, y, z) else { return };
        c.ticks += 1;
        // (`!this.world.isMultiplayer`: a client's chest has the viewer count the server's block events set)
        let recount = !multiplayer && c.viewers != 0 && (c.ticks + x + y + z) % 200 == 0;
        if recount {
            // the players within 5 whose menu is a chest menu over this chest
            let b = crate::entity::Aabb::new(x as f64 - 5.0, y as f64 - 5.0, z as f64 - 5.0, (x + 6) as f64, (y + 6) as f64, (z + 6) as f64);
            let mut n = 0;
            for id in self.entities_in_box(None, &b) {
                if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
                    if let Some(crate::menu::MenuKind::Chest(inv)) = p.open_menu.as_ref().map(|m| m.kind.clone()) {
                        if inv.parts.contains(&(x, y, z)) {
                            n += 1;
                        }
                    }
                }
            }
            if let Some(c) = self.chest_entity(x, y, z) {
                c.viewers = n;
            }
        }
        let c = self.chest_entity(x, y, z).unwrap();
        c.last_progress = c.progress;
        let (viewers, progress, nb) = (c.viewers, c.progress, c.neighbors);
        let (west, east, north, south) = (nb[0], nb[1], nb[2], nb[3]);
        let mut sx = x as f64 + 0.5;
        let mut sz = z as f64 + 0.5;
        if south.is_some() {
            sz += 0.5;
        }
        if east.is_some() {
            sx += 0.5;
        }
        if viewers > 0 && progress == 0.0f32 && north.is_none() && west.is_none() {
            let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
            // (`World.playSound` of a client is silent: the pitch is drawn, the sound is the server's packet)
            if !self.is_multiplayer {
                self.entity_notify(EntityEvent::Sound { name: "random.chestopen", x: sx, y: y as f64 + 0.5, z: sz, volume: 0.5f32, pitch, except: None });
            }
        }
        if viewers == 0 && progress > 0.0f32 || viewers > 0 && progress < 1.0f32 {
            let before = progress;
            let c = self.chest_entity(x, y, z).unwrap();
            if viewers > 0 {
                c.progress += 0.1f32;
            } else {
                c.progress -= 0.1f32;
            }
            if c.progress > 1.0f32 {
                c.progress = 1.0f32;
            }
            let now = c.progress;
            if now < 0.5f32 && before >= 0.5f32 && north.is_none() && west.is_none() {
                let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
                // (`World.playSound` of a client is silent: the pitch is drawn, the sound is the server's packet)
                if !self.is_multiplayer {
                    self.entity_notify(EntityEvent::Sound { name: "random.chestclosed", x: sx, y: y as f64 + 0.5, z: sz, volume: 0.5f32, pitch, except: None });
                }
            }
            let c = self.chest_entity(x, y, z).unwrap();
            if c.progress < 0.0f32 {
                c.progress = 0.0f32;
            }
        }
    }

    /// `ChestBlockEntity.doEvent(type, data)`: type 1 sets the viewer count.
    pub(super) fn chest_do_event(&mut self, x: i32, y: i32, z: i32, kind: i32, data: i32) -> bool {
        if kind == 1 {
            if let Some(c) = self.chest_entity(x, y, z) {
                c.viewers = data;
            }
            true
        } else {
            false
        }
    }

    /// `onOpen` (`open` true) / `onClose` of each chest of a chest menu: the viewer count, its block event, the
    /// neighbour updates around it and below it.
    pub fn chest_viewer(&mut self, parts: &[(i32, i32, i32)], open: bool) {
        for &(x, y, z) in parts {
            let id = self.get_block(x, y, z);
            if !open && !is_chest(id) {
                // (a closed menu over a chest that is gone: getBlock is not a ChestBlock)
                continue;
            }
            let Some(c) = self.chest_entity(x, y, z) else { continue };
            if open {
                if c.viewers < 0 {
                    c.viewers = 0;
                }
                c.viewers += 1;
            } else {
                c.viewers -= 1;
            }
            let v = c.viewers;
            self.add_block_event(x, y, z, id, 1, v);
            self.update_neighbors(x, y, z, id);
            self.update_neighbors(x, y - 1, z, id);
            if id == crate::bp_ext::vox_blocks::BARREL {
                self.barrel_viewed(x, y, z, v);
            }
        }
    }

    /// `ChestBlock.getInventory(world, x, y, z)` for a menu: the chests (`chest_halves`) and the inventory's name.
    pub fn chest_menu_inventory(&mut self, x: i32, y: i32, z: i32) -> Option<ChestInventory> {
        let own = self.get_block(x, y, z);
        let parts = self.chest_halves(own, x, y, z)?;
        // (a chest with chests on several sides is nested `DoubleInventory`s: the slots are the chests' in `chest_halves`' order,
        // the name is the first custom one of them, else "container.chestDouble")
        let name = if parts.len() >= 2 { "container.chestDouble" } else { "container.chest" };
        let size = 27 * parts.len();
        Some(ChestInventory { parts, name, size })
    }

    /// The chests' contents as one list (27 slots each, in menu order).
    pub fn chest_contents(&mut self, parts: &[(i32, i32, i32)]) -> Vec<Option<crate::item::ItemStack>> {
        let mut out = Vec::new();
        for &(x, y, z) in parts {
            match self.chest_entity(x, y, z) {
                Some(c) => out.extend(c.inventory.iter().cloned()),
                None => out.extend(std::iter::repeat_n(None, 27)),
            }
        }
        out
    }

    /// Puts the chests' contents back after a menu worked on them; a chest whose slots changed is marked dirty
    /// (`markDirty`: the comparators next to it).
    pub fn chest_store(&mut self, parts: &[(i32, i32, i32)], items: &[Option<crate::item::ItemStack>]) {
        for (k, &(x, y, z)) in parts.iter().enumerate() {
            let slice = &items[k * 27..(k + 1) * 27];
            let changed = match self.chest_entity(x, y, z) {
                Some(c) => {
                    let differs = c.inventory.iter().zip(slice).any(|(a, b)| match (a, b) {
                        (None, None) => false,
                        (Some(a), Some(b)) => a.id != b.id || a.size != b.size || a.metadata != b.metadata,
                        _ => true,
                    });
                    c.inventory = slice.to_vec();
                    differs
                }
                None => false,
            };
            if changed {
                self.notify_block_entity_changed(x, z);
                let id = self.get_block(x, y, z);
                if crate::block::by_id(id).is_some() {
                    self.update_neighbor_comparators(x, y, z, id);
                }
            }
        }
    }
}

impl World {
    /// The (cook, fuel, total fuel) times of the furnace block entity that left the world at (x, y, z) last: an open menu of it still reads
    /// them (the removed object keeps its fields and is not ticked again).
    pub fn gone_furnace(&self, x: i32, y: i32, z: i32) -> Option<(i32, i32, i32)> {
        self.gone_furnaces.iter().find(|g| g.0 == (x, y, z)).map(|g| g.1)
    }

    /// A furnace's three slots and its (cook, fuel, total fuel) times.
    pub fn furnace_state(&mut self, x: i32, y: i32, z: i32) -> Option<(Vec<Option<crate::item::ItemStack>>, i32, i32, i32)> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Furnace(f)) => Some((f.inventory.clone(), f.cook_time, f.fuel_time, f.total_fuel_time)),
            _ => None,
        }
    }

    /// Puts a furnace's slots back after a menu worked on them (setItem caps at 64; a changed furnace is marked dirty).
    pub fn furnace_store(&mut self, x: i32, y: i32, z: i32, items: &[Option<crate::item::ItemStack>]) {
        let changed = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Furnace(f)) => {
                let differs = f.inventory.iter().zip(items).any(|(a, b)| match (a, b) {
                    (None, None) => false,
                    (Some(a), Some(b)) => a.id != b.id || a.size != b.size || a.metadata != b.metadata,
                    _ => true,
                });
                f.inventory = items.iter().map(|s| s.clone().map(|mut s| { if s.size > 64 { s.size = 64; } s })).collect();
                differs
            }
            _ => false,
        };
        if changed {
            self.notify_block_entity_changed(x, z);
            let id = self.get_block(x, y, z);
            if crate::block::by_id(id).is_some() {
                self.update_neighbor_comparators(x, y, z, id);
            }
        }
    }
}

impl World {
    fn ender_entity(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::block_entity::EnderChestBlockEntity> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::EnderChest(c)) => Some(c),
            _ => None,
        }
    }

    /// `EnderChestBlock.use(...)`: true; with a block entity and no solid block above, the player's ender chest opens.
    pub(super) fn ender_chest_use(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.ender_entity(x, y, z).is_none() {
            return false;
        }
        !self.is_solid_block(x, y + 1, z)
    }

    /// `EnderChestBlockEntity.tick()`: every 20 ticks the viewer count goes out as a block event; the lid opens and
    /// closes by a tenth per tick, with its sounds.
    pub(super) fn ender_chest_tick(&mut self, x: i32, y: i32, z: i32) {
        let Some(c) = self.ender_entity(x, y, z) else { return };
        c.ticks = c.ticks.wrapping_add(1);
        let event = c.ticks % 20 * 4 == 0;
        let viewers = c.viewers;
        if event {
            if self.is_multiplayer {
                // (`World.addBlockEvent` on a client runs `doEvent` at once: the chest sets its viewer count to the one it has)
            } else {
                self.add_block_event(x, y, z, 130, 1, viewers);
            }
        }
        let c = self.ender_entity(x, y, z).unwrap();
        c.last_progress = c.progress;
        let (viewers, progress) = (c.viewers, c.progress);
        let (sx, sy, sz) = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
        if viewers > 0 && progress == 0.0f32 {
            let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
            // (`World.playSound` of a client is silent: the pitch is drawn, the sound is the server's packet)
            if !self.is_multiplayer {
                // (`bp_ender_chest_sound`: the ender chest's own sound key, the client plays its file or `random.chestopen`; the same draws)
                let name = if self.backports.is(mc_backports::Feature::EnderChestSound) { "bp.enderchest.open" } else { "random.chestopen" };
                self.entity_notify(EntityEvent::Sound { name, x: sx, y: sy, z: sz, volume: 0.5f32, pitch, except: None });
            }
        }
        if viewers == 0 && progress > 0.0f32 || viewers > 0 && progress < 1.0f32 {
            let before = progress;
            let c = self.ender_entity(x, y, z).unwrap();
            if viewers > 0 {
                c.progress += 0.1f32;
            } else {
                c.progress -= 0.1f32;
            }
            if c.progress > 1.0f32 {
                c.progress = 1.0f32;
            }
            let now = c.progress;
            if now < 0.5f32 && before >= 0.5f32 {
                let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
                // (`World.playSound` of a client is silent: the pitch is drawn, the sound is the server's packet)
                if !self.is_multiplayer {
                    let name = if self.backports.is(mc_backports::Feature::EnderChestSound) { "bp.enderchest.close" } else { "random.chestclosed" };
                    self.entity_notify(EntityEvent::Sound { name, x: sx, y: sy, z: sz, volume: 0.5f32, pitch, except: None });
                }
            }
            let c = self.ender_entity(x, y, z).unwrap();
            if c.progress < 0.0f32 {
                c.progress = 0.0f32;
            }
        }
    }

    /// The block-entity phase of `World.tickEntities` on a client, for the block entities that show something: the ticking list in order, a
    /// chest ticks (`updateShape`, its lid), an ender chest ticks (its lid), a beacon ticks (every 80 ticks it measures its pyramid; the
    /// effects are the server's). The sounds a lid makes are the world's `playSound` (a client's listener of it is silent); the draws of
    /// their pitches are made.
    pub fn client_tick_list(&mut self) {
        let list = self.be_list.clone();
        for (x, y, z) in list {
            if !self.is_chunk_loaded_at(x >> 4, z >> 4) {
                continue;
            }
            let key = crate::chunk::BlockPos { x: x & 15, y, z: z & 15 };
            match self.chunk_at(x >> 4, z >> 4).block_entities.get(&key) {
                Some(BlockEntity::Chest(_)) => self.chest_tick(x, y, z),
                Some(BlockEntity::EnderChest(_)) => self.ender_chest_tick(x, y, z),
                Some(BlockEntity::Beacon { .. }) => self.beacon_tick(x, y, z),
                Some(BlockEntity::MobSpawner(_)) => self.client_spawner_tick(x, y, z),
                _ => {}
            }
        }
    }

    /// `BlockWithBlockEntity.doEvent` for the chests: `getBlockEntity(x, y, z).doEvent(type, data)`, whichever chest kind is there.
    pub(super) fn block_entity_do_event(&mut self, x: i32, y: i32, z: i32, kind: i32, data: i32) -> bool {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(c)) if kind == 1 => c.viewers = data,
            Some(BlockEntity::EnderChest(c)) if kind == 1 => c.viewers = data,
            // MobSpawnerBlockEntity.doEvent -> MobSpawner.doEvent(1) on a client: the delay restarts at the minimum
            Some(BlockEntity::MobSpawner(s)) if kind == 1 => s.delay = s.min_spawn_delay,
            _ => return false,
        }
        true
    }

    /// `EnderChestBlockEntity.doEvent(type, data)`: type 1 sets the viewer count.
    pub(super) fn ender_chest_do_event(&mut self, x: i32, y: i32, z: i32, kind: i32, data: i32) -> bool {
        if kind == 1 {
            if let Some(c) = self.ender_entity(x, y, z) {
                c.viewers = data;
            }
            true
        } else {
            false
        }
    }

    /// `EnderChestBlockEntity.onOpen()` (`open`) / `onClose()`: the viewer count and its block event. The chest may be
    /// gone by the time a menu closes (its entity object lived on in vanilla; the event is dropped by the block check).
    pub fn ender_chest_viewer(&mut self, x: i32, y: i32, z: i32, open: bool) {
        let Some(c) = self.ender_entity(x, y, z) else { return };
        if open {
            c.viewers += 1;
        } else {
            c.viewers -= 1;
        }
        let v = c.viewers;
        self.add_block_event(x, y, z, 130, 1, v);
    }
}
