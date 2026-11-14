//! Block entities in the world (`World.getBlockEntity` / `setBlockEntity`, `WorldChunk.getBlockEntityAt` /
//! `setBlockEntityAt`), `World.updateNeighborComparators`, and the chest block (`ChestBlock.onAdded` /
//! `updateState`, `ChestBlockEntity.setItem` + `markDirty`), bug-for-bug.
//!
//! Not modelled: the world's ticking block-entity list for the kinds that do nothing when ticked (moving blocks have
//! theirs: [`pistons`]), the cached block and metadata (`clearBlockCache`). The items a removed chest drops (entities) are recorded in
//! [`World::dropped_items`].

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::item::ItemStack;
use mc_jvm::JString;

const CHEST: i32 = 54;
const DISPENSER: i32 = 23;

/// `Facings.X_OFFSET`, `Facings.Z_OFFSET` (south, west, north, east).
const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];

impl World {
    /// `World.getBlockEntity(x, y, z)` -> `WorldChunk.getBlockEntityAt`: the stored block entity, or for a block that
    /// has one, a new one (`createBlockEntity` + `setBlockEntity`); None otherwise or outside y 0..255. A moving
    /// block entity waiting in the pending list is only found through `lookup_block_entity`.
    pub fn get_block_entity(&mut self, x: i32, y: i32, z: i32) -> Option<&mut BlockEntity> {
        if !self.y_in_world(y) {
            return None;
        }
        if matches!(self.lookup_block_entity(x, y, z), pistons::Found::None) {
            return None;
        }
        let key = BlockPos { x: x & 15, y, z: z & 15 };
        self.chunk_at(x >> 4, z >> 4).block_entities.get_mut(&key)
    }

    /// `World.setBlockEntity(x, y, z, be)` -> `WorldChunk.setBlockEntityAt`: stored only if the block there has a
    /// block entity (an existing one is replaced; vanilla marks it removed). Moving blocks: `set_moving_block_entity`.
    ///
    /// While the block entities tick (`isTickingBlockEntities`) vanilla puts the new one on `pendingBlockEntities` (an older pending one at
    /// the same position is marked removed) and moves it to the list and the chunk after the loop, calling `notifyBlockChanged` for it;
    /// `getBlockEntity` finds it on the pending list meanwhile and nothing reads the chunk's map in between, so the port stores it at once
    /// (it ticks from the next tick on either way) and queues the notification for the end of the loop.
    pub fn set_block_entity(&mut self, x: i32, y: i32, z: i32, be: BlockEntity) {
        let id = self.get_block(x, y, z);
        if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
            let key = BlockPos { x: x & 15, y, z: z & 15 };
            let chunk = self.loaded_mut(x >> 4, z >> 4);
            chunk.block_entities.insert(key, be);
            chunk.forget_kept_block_entity(x, y, z);
            self.be_list_add(x, y, z);
            if self.ticking_block_entities {
                self.be_pending_notify.retain(|&p| p != (x, y, z));
                self.be_pending_notify.push((x, y, z));
            }
        }
    }

    /// `World.removeBlockEntity(x, y, z)` called between two ticks (a probe's call: the block stays, the block entity goes, and the next
    /// `getBlockEntity` makes a new one from nothing).
    pub fn remove_block_entity_between_ticks(&mut self, x: i32, y: i32, z: i32) {
        self.remove_block_entity(x, y, z);
    }

    /// `World.updateNeighborComparators(x, y, z, block)`: comparators next to the block, or behind a solid block
    /// next to it, get `neighborChanged`. Comparators get the call.
    pub fn update_neighbor_comparators(&mut self, x: i32, y: i32, z: i32, _block: i32) {
        for f in 0..4 {
            let (nx, nz) = (x + FACING_X[f], z + FACING_Z[f]);
            let id = self.get_block(nx, y, nz);
            if id != 0 {
                if id == 149 || id == 150 {
                    self.neighbor_changed(nx, y, nz, _block);
                } else if block::is_solid(id) {
                    let (n2x, n2z) = (nx + FACING_X[f], nz + FACING_Z[f]);
                    let id2 = self.get_block(n2x, y, n2z);
                    if id2 == 149 || id2 == 150 {
                        self.neighbor_changed(n2x, y, n2z, _block);
                    }
                }
            }
        }
    }

    /// `CommandBlock.neighborChanged`: on the server a rising edge of the neighbour signal sets metadata bit 0 (flags 4: no
    /// client update) and schedules the block's tick (`getTickRate` 1); a falling edge clears the bit.
    pub(super) fn command_block_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if !self.is_multiplayer {
            let powered = self.has_neighbor_signal(x, y, z);
            let meta = self.get_block_metadata(x, y, z);
            let triggered = meta & 1 != 0;
            if powered && !triggered {
                self.set_block_metadata(x, y, z, meta | 1, 4);
                self.schedule_tick(x, y, z, 137, 1, 0);
            } else if !powered && triggered {
                self.set_block_metadata(x, y, z, meta & -2, 4);
            }
        }
    }

    /// `CommandBlock.tick`: the block entity runs its command (`CommandBlockBlockEntity.run`: nothing on a client; the server
    /// runs it when `enable-command-block` is on, see [`ServerHooks::command_block_run`]), the count it returns is kept and the
    /// comparators around learn it.
    pub(super) fn command_block_tick(&mut self, x: i32, y: i32, z: i32) {
        if !matches!(self.get_block_entity(x, y, z), Some(BlockEntity::Command { .. })) {
            return;
        }
        let count = if self.is_multiplayer { 0 } else { self.with_hooks(|h, w| h.command_block_run(w, x, y, z)).unwrap_or(0) };
        // (the command may have replaced the block: the cast would then fail. A command that does so is not ported.)
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Command { success_count, .. }) => *success_count = count,
            other => panic!("a command that removes its own command block is not ported ({other:?})"),
        }
        self.update_neighbor_comparators(x, y, z, 137);
    }

    /// `CommandBlockBlockEntity.setCommand(command)` on the block entity at (x, y, z) (`markDirty`: the neighbouring
    /// comparators), then `World.notifyBlockChanged` (the watchers get the block's update and its block entity packet), as
    /// `MC|AdvCdm` does; false (nothing happens) when there is no command block entity there.
    pub fn command_block_set_command(&mut self, x: i32, y: i32, z: i32, command: JString) -> bool {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Command { command: c, .. }) => *c = command,
            _ => return false,
        }
        self.block_entity_mark_dirty(x, y, z);
        self.notify_block_changed(x, y, z);
        true
    }

    /// `ChestBlockEntity.setItem(slot, stack)` on the chest at (x, y, z), then `markDirty` (with a world:
    /// `updateNeighborComparators` for the chest block).
    pub fn chest_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(c)) => c.set_item(slot, stack),
            other => panic!("ClassCastException: not a chest ({other:?})"),
        }
        self.notify_block_entity_changed(x, z);
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_some() {
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// `FurnaceBlockEntity.setItem` (no `markDirty`): the size is cut to 64.
    pub fn furnace_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, mut stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Furnace(f)) => {
                if stack.size > 64 {
                    stack.size = 64;
                }
                f.inventory[slot as usize] = Some(stack);
            }
            other => panic!("ClassCastException: not a furnace ({other:?})"),
        }
    }

    /// `HopperBlockEntity.setItem` (no `markDirty`): the size is cut to 64.
    pub fn hopper_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, mut stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Hopper(h)) => {
                if stack.size > 64 {
                    stack.size = 64;
                }
                h.inventory[slot as usize] = Some(stack);
            }
            other => panic!("ClassCastException: not a hopper ({other:?})"),
        }
    }

    /// `DispenserBlockEntity.setItem` + `markDirty` (`updateNeighborComparators` with the dispenser).
    pub fn dispenser_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => d.set_item(slot, stack),
            other => panic!("ClassCastException: not a dispenser ({other:?})"),
        }
        self.notify_block_entity_changed(x, z);
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_some() {
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// The container block object's own Random (`ChestBlock.random` ...): one per block id, seeded 6000 + the id as the
    /// oracle pins it (`container_seed` sets another base).
    fn container_random(&mut self, block: i32) -> &mut mc_jvm::JavaRandom {
        let base = self.container_seed;
        self.container_randoms.entry(block).or_insert_with(|| mc_jvm::JavaRandom::new(base + block as i64))
    }

    /// `ChestBlock.onRemoved`'s scatter of one stack (the same in the furnace, dispenser and hopper blocks): an offset
    /// in the block, then pieces of 10-30 thrown by Gaussians of 0.05 (+0.2 up).
    fn container_scatter(&mut self, block: i32, x: i32, y: i32, z: i32, mut stack: ItemStack) {
        let r = self.container_random(block).clone();
        let fx = r.next_float() * 0.8f32 + 0.1f32;
        let fy = r.next_float() * 0.8f32 + 0.1f32;
        let fz = r.next_float() * 0.8f32 + 0.1f32;
        while stack.size > 0 {
            let mut n = r.next_int_bounded(21) + 10;
            if n > stack.size {
                n = stack.size;
            }
            stack.size -= n;
            let mut it = crate::entity::ItemEntity::new((x as f32 + fx) as f64, (y as f32 + fy) as f64, (z as f32 + fz) as f64, ItemStack::new(stack.id, n, stack.metadata));
            it.base.velocity_x = (r.next_gaussian() as f32 * 0.05f32) as f64;
            it.base.velocity_y = (r.next_gaussian() as f32 * 0.05f32 + 0.2f32) as f64;
            it.base.velocity_z = (r.next_gaussian() as f32 * 0.05f32) as f64;
            // (all but the brewing stand copy the stack's tags onto the pieces)
            if block != 117 && stack.nbt.is_some() {
                it.stack.nbt = stack.nbt.clone();
            }
            it.velocity_set = true;
            self.add_entity(crate::entity::Entity::Item(it));
        }
        *self.container_random(block) = r;
    }

    /// `onRemoved` of the blocks with a block entity (`Chunk.setBlockIdWithMetadata` calls it for the old block whatever
    /// the new one is): the ones that drop their stored items (`ChestBlock`, `DispenserBlock`, `FurnaceBlock`,
    /// `HopperBlock`, `BrewingStandBlock`: each item scatters as entities with the block object's own Random; the
    /// chests, dispensers, furnaces and hoppers then `updateNeighborComparators` with the old block), the skull (`SkullBlock`:
    /// its item drops when the metadata's bit 8 is clear), the jukebox (`removeRecord`), and then
    /// `BlockWithBlockEntity.onRemoved` -> `removeBlockEntity`, which every provider's `onRemoved` reaches.
    pub(super) fn block_entity_on_removed(&mut self, x: i32, y: i32, z: i32, old: i32, old_meta: i32) {
        if old == 84 {
            // JukeboxBlock.onRemoved: removeRecord, then BlockWithBlockEntity.onRemoved
            self.jukebox_remove_record(x, y, z);
        }
        // FurnaceBlock.onRemoved with ignoreBlockRemoval set (a lit-state swap) drops nothing
        let skip_drops = (old == 61 || old == 62) && self.ignore_furnace_removal;
        if !skip_drops && matches!(old, CHEST | 146 | 207 | DISPENSER | 158 | 61 | 62 | 154 | 117 | 240) {
            // the stored stacks of the block entity there, when one is (vanilla: `getBlockEntity` then `instanceof`)
            let items = match self.get_block_entity(x, y, z) {
                None => None,
                // (207: the VOX barrel's contents scatter as a chest's do)
                Some(BlockEntity::Chest(c)) if old == CHEST || old == 146 || old == 207 => Some(c.inventory.clone()),
                Some(BlockEntity::Dispenser(d)) if old == DISPENSER => Some(d.inventory.clone()),
                Some(BlockEntity::Dropper(d)) if old == 158 => Some(d.inventory.clone()),
                Some(BlockEntity::Furnace(f)) if old == 61 || old == 62 => Some(f.inventory.clone()),
                Some(BlockEntity::Hopper(h)) if old == 154 => Some(h.inventory.clone()),
                Some(BlockEntity::BrewingStand(b)) if old == 117 => Some(b.inventory.clone()),
                Some(BlockEntity::Sonar(s)) if old == 240 => Some(vec![s.fuel.clone()]),
                Some(other) => panic!("ClassCastException: block entity of {old} expected, got {other:?}"),
            };
            if let Some(items) = items {
                if self.entities_ticked {
                    // each non-empty stack scatters as item entities of 10-30, with the block object's own Random
                    // (unseeded in vanilla; the oracle pins it to 6000 + the block id, see `container_random`)
                    for s in items.into_iter().flatten() {
                        self.container_scatter(old, x, y, z, s);
                    }
                } else {
                    // (before entities tick - generation and the tests of it - the drops are recorded only)
                    for s in items.into_iter().flatten() {
                        self.dropped_items.push((x, y, z, s));
                    }
                }
                // BrewingStandBlock.onRemoved has no updateNeighborComparators; the others do
                if old != 117 {
                    self.update_neighbor_comparators(x, y, z, old);
                }
            }
        }
        if old == 144 && old_meta & 8 == 0 {
            // SkullBlock.onRemoved (not multiplayer): the skull item of the stored type drops (its metadata is the type)
            let (skull_type, owner) = match self.get_block_entity(x, y, z) {
                Some(BlockEntity::Skull { skull_type, extra_type, .. }) => (*skull_type, (*skull_type == 3 && !extra_type.0.is_empty()).then(|| extra_type.clone())),
                other => panic!("ClassCastException: skull block entity expected, got {other:?}"),
            };
            let mut stack = ItemStack::new(397, 1, skull_type);
            if let Some(name) = owner {
                // a player head keeps its owner: the tag `SkullOwner`
                let mut tag = crate::nbt::NbtCompound::new();
                tag.put("SkullOwner", crate::nbt::Nbt::String(name));
                stack.nbt = Some(tag);
            }
            self.drop_item_stack(x, y, z, stack);
        }
        // World.removeBlockEntity: getBlockEntity first (which creates one if the new block has a block entity and
        // none is stored), then WorldChunk.removeBlockEntityAt (the chunk is loaded); a chest's markRemoved tells its
        // neighbours (updateShape)
        self.remove_block_entity_marked(x, y, z, old);
    }

    /// `World.removeBlockEntity(x, y, z)` for a block that was `old` there: `getBlockEntity` first (which makes one if the block
    /// now there has one and none is stored), then `WorldChunk.removeBlockEntityAt`, whose `markRemoved` makes a chest tell its
    /// neighbours (`updateShape`).
    pub(super) fn remove_block_entity_marked(&mut self, x: i32, y: i32, z: i32, old: i32) {
        let chest_type = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(c)) if old == CHEST || old == 146 => Some(c.chest_type),
            _ => None,
        };
        self.remove_block_entity(x, y, z);
        if let Some(t) = chest_type {
            self.chest_mark_removed(x, y, z, t);
        }
    }

    /// `ClientWorld.updateChunk(x, z, true)` over a chunk that is loaded: the new `WorldChunk` has no block entities (the old chunk's stay
    /// in its object); the client makes them again when it draws the blocks.
    pub fn client_forget_block_entities(&mut self, cx: i32, cz: i32) {
        self.be_list.retain(|&(x, _, z)| !(x >> 4 == cx && z >> 4 == cz));
        if let Some(c) = self.chunks.get_mut(&(cx, cz)) {
            c.block_entities.clear();
        }
    }

    /// `BlockEntityProvider`: a block with a block entity.
    fn is_block_entity_provider(id: i32) -> bool {
        id > 0 && block::by_id(id).is_some_and(|b| b.has_block_entity)
    }

    /// `WorldChunk.setBlockWithMetadataAt` on a client, the step after the new block id is stored (`isMultiplayer`: no `onRemoved`): the
    /// block entity of an old block that has one and is not the new block is removed (`World.removeBlockEntity`).
    pub fn client_block_entity_removed(&mut self, x: i32, y: i32, z: i32, old: i32, new: i32) {
        if old != 0 && Self::is_block_entity_provider(old) && old != new {
            self.remove_block_entity_marked(x, y, z, old);
        }
    }

    /// `WorldChunk.setBlockWithMetadataAt`'s last step on a client: a new block that has a block entity gets one (`getBlockEntityAt`
    /// makes it) and the entity forgets what it cached of its block (`clearBlockCache`: a chest looks at its neighbours again); for an
    /// air block the old block's entity, if one is still there, forgets too.
    pub fn client_block_entity_placed(&mut self, x: i32, y: i32, z: i32, old: i32, new: i32) {
        if new != 0 {
            if Self::is_block_entity_provider(new) {
                self.client_clear_block_cache(x, y, z);
            }
        } else if old > 0 && Self::is_block_entity_provider(old) {
            self.client_clear_block_cache(x, y, z);
        }
    }

    /// `getBlockEntityAt(..).clearBlockCache()` when there is one.
    fn client_clear_block_cache(&mut self, x: i32, y: i32, z: i32) {
        if let Some(BlockEntity::Chest(c)) = self.get_block_entity(x, y, z) {
            c.shape_checked = false;
        }
    }

    /// `ChestBlock.onAdded`: `updateState` here, then for each horizontal neighbour chest (z-1, z+1, x-1, x+1).
    pub(super) fn chest_on_added(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.chest_update_state(id, x, y, z);
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        if n == id {
            self.chest_update_state(id, x, y, z - 1);
        }
        if s == id {
            self.chest_update_state(id, x, y, z + 1);
        }
        if w == id {
            self.chest_update_state(id, x - 1, y, z);
        }
        if e == id {
            self.chest_update_state(id, x + 1, y, z);
        }
    }

    /// `ChestBlock.updateState`: the facing (metadata 2..5) from neighbouring chests and solid blocks, set with
    /// `setBlockMetadata(..., 3)`. (Vanilla's initial `var9 = 4` is never read; kept.)
    #[allow(unused_assignments)]
    fn chest_update_state(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let solid = |id: i32| block::is_solid_render(id);
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        let mut facing = 4;
        if n == id || s == id {
            let dz = if n == id { z - 1 } else { z + 1 };
            let w2 = self.get_block(x - 1, y, dz);
            let e2 = self.get_block(x + 1, y, dz);
            facing = 5;
            let other = if n == id { self.get_block_metadata(x, y, z - 1) } else { self.get_block_metadata(x, y, z + 1) };
            if other == 4 {
                facing = 4;
            }
            if (solid(w) || solid(w2)) && !solid(e) && !solid(e2) {
                facing = 5;
            }
            if (solid(e) || solid(e2)) && !solid(w) && !solid(w2) {
                facing = 4;
            }
        } else if w != id && e != id {
            facing = 3;
            if solid(n) && !solid(s) {
                facing = 3;
            }
            if solid(s) && !solid(n) {
                facing = 2;
            }
            if solid(w) && !solid(e) {
                facing = 5;
            }
            if solid(e) && !solid(w) {
                facing = 4;
            }
        } else {
            let dx = if w == id { x - 1 } else { x + 1 };
            let n2 = self.get_block(dx, y, z - 1);
            let s2 = self.get_block(dx, y, z + 1);
            facing = 3;
            let other = if w == id { self.get_block_metadata(x - 1, y, z) } else { self.get_block_metadata(x + 1, y, z) };
            if other == 2 {
                facing = 2;
            }
            if (solid(n) || solid(n2)) && !solid(s) && !solid(s2) {
                facing = 3;
            }
            if (solid(s) || solid(s2)) && !solid(n) && !solid(n2) {
                facing = 2;
            }
        }
        self.set_block_metadata(x, y, z, facing, 3);
    }
}
