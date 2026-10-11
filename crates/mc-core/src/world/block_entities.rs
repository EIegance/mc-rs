//! Block entities in the world (`World.getBlockEntity` / `setBlockEntity`, `WorldChunk.getBlockEntityAt` /
//! `setBlockEntityAt`), `World.updateNeighborComparators`, and the chest block (`ChestBlock.onAdded` /
//! `updateState`, `ChestBlockEntity.setItem` + `markDirty`), bug-for-bug.
//!
//! Not modelled: the world's ticking block-entity list (`World.blockEntities`; nothing ticks here), the cached block
//! and metadata (`clearBlockCache`). The items a removed chest drops (entities) are recorded in
//! [`World::dropped_items`].

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::item::ItemStack;

const CHEST: i32 = 54;
const DISPENSER: i32 = 23;

/// `Facings.X_OFFSET`, `Facings.Z_OFFSET` (south, west, north, east).
const FACING_X: [i32; 4] = [0, -1, 0, 1];
const FACING_Z: [i32; 4] = [1, 0, -1, 0];

impl World {
    /// `World.getBlockEntity(x, y, z)` -> `WorldChunk.getBlockEntityAt`: the stored block entity, or for a block that
    /// has one, a new one (`createBlockEntity` + `setBlockEntity`); None otherwise or outside y 0..255.
    pub fn get_block_entity(&mut self, x: i32, y: i32, z: i32) -> Option<&mut BlockEntity> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = BlockPos { x: x & 15, y, z: z & 15 };
        if self.chunk_at(x >> 4, z >> 4).block_entities.get(&key).is_none() {
            let id = self.get_block(x, y, z);
            if id <= 0 || !block::by_id(id).is_some_and(|b| b.has_block_entity) {
                return None;
            }
            let be = BlockEntity::create(id).unwrap_or_else(|| panic!("block entity of block {id} not ported yet"));
            self.set_block_entity(x, y, z, be);
        }
        self.chunk_at(x >> 4, z >> 4).block_entities.get_mut(&key)
    }

    /// `World.setBlockEntity(x, y, z, be)` -> `WorldChunk.setBlockEntityAt`: stored only if the block there has a
    /// block entity (an existing one is replaced; vanilla marks it removed).
    pub fn set_block_entity(&mut self, x: i32, y: i32, z: i32, be: BlockEntity) {
        let id = self.get_block(x, y, z);
        if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
            let key = BlockPos { x: x & 15, y, z: z & 15 };
            self.loaded_mut(x >> 4, z >> 4).block_entities.insert(key, be);
        }
    }

    /// `World.updateNeighborComparators(x, y, z, block)`: comparators next to the block, or behind a solid block
    /// next to it, get `neighborChanged`. Comparators are not ported (panics if one is found).
    pub fn update_neighbor_comparators(&mut self, x: i32, y: i32, z: i32, _block: i32) {
        for f in 0..4 {
            let (nx, nz) = (x + FACING_X[f], z + FACING_Z[f]);
            let id = self.get_block(nx, y, nz);
            if id != 0 {
                if id == 149 || id == 150 {
                    panic!("comparator neighborChanged not ported yet");
                } else if block::is_solid(id) {
                    let id2 = self.get_block(nx + FACING_X[f], y, nz + FACING_Z[f]);
                    assert!(id2 != 149 && id2 != 150, "comparator neighborChanged not ported yet");
                }
            }
        }
    }

    /// `ChestBlockEntity.setItem(slot, stack)` on the chest at (x, y, z), then `markDirty` (with a world:
    /// `updateNeighborComparators` for the chest block).
    pub fn chest_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(c)) => c.set_item(slot, stack),
            other => panic!("ClassCastException: not a chest ({other:?})"),
        }
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_some() {
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// `DispenserBlockEntity.setItem` + `markDirty` (`updateNeighborComparators` with the dispenser).
    pub fn dispenser_set_item(&mut self, x: i32, y: i32, z: i32, slot: i32, stack: ItemStack) {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Dispenser(d)) => d.set_item(slot, stack),
            other => panic!("ClassCastException: not a dispenser ({other:?})"),
        }
        let id = self.get_block(x, y, z);
        if block::by_id(id).is_some() {
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// `onRemoved` of the blocks with a block entity: `ChestBlock.onRemoved` (if its block entity is there: drops the
    /// items as entities - with the block object's own unseeded Random, not modelled - and
    /// `updateNeighborComparators` with the old block), then `BlockWithBlockEntity.onRemoved` -> `removeBlockEntity`.
    pub(super) fn block_entity_on_removed(&mut self, x: i32, y: i32, z: i32, old: i32) {
        if old == CHEST || old == DISPENSER || old == 61 {
            // DispenserBlock.onRemoved: the same (its own unseeded Random places the item entities)
            let items = match self.get_block_entity(x, y, z) {
                None => None,
                Some(BlockEntity::Chest(c)) if old == CHEST => Some(c.inventory.clone()),
                Some(BlockEntity::Dispenser(d)) if old == DISPENSER => Some(d.inventory.clone()),
                Some(BlockEntity::Furnace(f)) if old == 61 => Some(f.inventory.clone()),
                Some(other) => panic!("ClassCastException: block entity of {old} expected, got {other:?}"),
            };
            if let Some(items) = items {
                // each non-empty stack becomes item entities (split and placed with the block's unseeded Random: not
                // reproducible, so refused once entities tick - before that they are recorded only)
                assert!(
                    !(self.entities_ticked && items.iter().any(|s| s.is_some())),
                    "a container's contents dropped while entities tick (the block's unseeded Random) is not ported"
                );
                for s in items.into_iter().flatten() {
                    self.dropped_items.push((x, y, z, s));
                }
                self.update_neighbor_comparators(x, y, z, old);
            }
        }
        // World.removeBlockEntity: getBlockEntity first (which creates one if the new block has a block entity and
        // none is stored), then WorldChunk.removeBlockEntityAt (the chunk is loaded)
        self.get_block_entity(x, y, z);
        let key = BlockPos { x: x & 15, y, z: z & 15 };
        self.loaded_mut(x >> 4, z >> 4).block_entities.remove(&key);
    }

    /// `ChestBlock.onAdded`: `updateState` here, then for each horizontal neighbour chest (z-1, z+1, x-1, x+1).
    pub(super) fn chest_on_added(&mut self, x: i32, y: i32, z: i32) {
        self.chest_update_state(x, y, z);
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        if n == CHEST {
            self.chest_update_state(x, y, z - 1);
        }
        if s == CHEST {
            self.chest_update_state(x, y, z + 1);
        }
        if w == CHEST {
            self.chest_update_state(x - 1, y, z);
        }
        if e == CHEST {
            self.chest_update_state(x + 1, y, z);
        }
    }

    /// `ChestBlock.updateState`: the facing (metadata 2..5) from neighbouring chests and solid blocks, set with
    /// `setBlockMetadata(..., 3)`. (Vanilla's initial `var9 = 4` is never read; kept.)
    #[allow(unused_assignments)]
    fn chest_update_state(&mut self, x: i32, y: i32, z: i32) {
        let solid = |id: i32| block::is_solid_render(id);
        let n = self.get_block(x, y, z - 1);
        let s = self.get_block(x, y, z + 1);
        let w = self.get_block(x - 1, y, z);
        let e = self.get_block(x + 1, y, z);
        let mut facing = 4;
        if n == CHEST || s == CHEST {
            let dz = if n == CHEST { z - 1 } else { z + 1 };
            let w2 = self.get_block(x - 1, y, dz);
            let e2 = self.get_block(x + 1, y, dz);
            facing = 5;
            let other = if n == CHEST { self.get_block_metadata(x, y, z - 1) } else { self.get_block_metadata(x, y, z + 1) };
            if other == 4 {
                facing = 4;
            }
            if (solid(w) || solid(w2)) && !solid(e) && !solid(e2) {
                facing = 5;
            }
            if (solid(e) || solid(e2)) && !solid(w) && !solid(w2) {
                facing = 4;
            }
        } else if w != CHEST && e != CHEST {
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
            let dx = if w == CHEST { x - 1 } else { x + 1 };
            let n2 = self.get_block(dx, y, z - 1);
            let s2 = self.get_block(dx, y, z + 1);
            facing = 3;
            let other = if w == CHEST { self.get_block_metadata(x - 1, y, z) } else { self.get_block_metadata(x + 1, y, z) };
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
