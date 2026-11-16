//! VOX workstation stores (alpha 5, A5-0 contract; the producers and the deliveries are A5-3). A store is a record per workstation position in
//! `VoxWorld.stores`, saved in `mcrs_villages.dat` (`Stores`, `VILLAGES_VERSION` 4). Villager-only: no block entity, no chunk-format change, and no way for a
//! player to open it or take from it (they read a snapshot, [`VoxWorld::store_view`], through the Stores message). Breaking the workstation loses the items
//! (user 2026-11-15). Everything here is a HashMap lookup; nothing runs until a later slice calls it, and with `vox-village-work` off nothing calls it.

use super::*;
use crate::vox_ext::work::Store;
use crate::vox_ext::VoxWorld;

impl VoxWorld {
    /// Puts `stack` into the store at `pos` (made, as the store of profession `prof`, when there is none yet); returns how many did not fit
    /// (`stores.slots` stacks per store).
    pub fn store_put(&mut self, pos: [i32; 3], prof: u8, stack: &ItemStack) -> i32 {
        let slots = self.cfg.stores_slots.max(1) as usize;
        self.stores.entry(pos).or_insert_with(|| Store::new(prof)).put(slots, stack)
    }

    /// Takes up to `n` of `id`/`damage` out of the store at `pos`; returns how many came out (0 without a store).
    pub fn store_take(&mut self, pos: [i32; 3], id: i32, damage: i32, n: i32) -> i32 {
        self.stores.get_mut(&pos).map_or(0, |s| s.take(id, damage, n))
    }

    /// How many of `id`/`damage` the store at `pos` holds.
    pub fn store_count(&self, pos: [i32; 3], id: i32, damage: i32) -> i32 {
        self.stores.get(&pos).map_or(0, |s| s.count(id, damage))
    }

    /// The workstation at `pos` is gone: its store and everything in it are lost. Returns whether there was one.
    pub fn store_drop_at(&mut self, pos: [i32; 3]) -> bool {
        self.stores.remove(&pos).is_some()
    }

    /// A read-only look at a store (what the Economy tab and the trade screen's Village tab show; the player cannot change it).
    pub fn store_view(&self, pos: [i32; 3]) -> Option<&Store> {
        self.stores.get(&pos)
    }
}

impl World {
    /// The block-change hook of the stores (called from the POI hook, `poi.rs`): a block was written at `(x, y, z)`; when a store is there and the block is no longer
    /// the workstation of its profession, the store and its items are lost. One map lookup, none while there are no stores.
    pub(in crate::world) fn vox_stores_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let Some(prof) = self.vox.as_ref().filter(|v| !v.stores.is_empty()).and_then(|v| v.stores.get(&[x, y, z])).map(|s| s.prof) else { return };
        let id = self.get_block(x, y, z);
        let still = Prof::from_id(prof).and_then(|p| p.workstation()).is_some_and(|b| i32::from(b) == id);
        if !still {
            if let Some(v) = self.vox.as_mut() {
                v.store_drop_at([x, y, z]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::walk_tests::{flat, put};
    use super::*;

    fn vox() -> VoxWorld {
        VoxWorld::new(std::sync::Arc::new(VoxConfig::default()))
    }

    #[test]
    fn vox_a5_the_store_api_puts_takes_counts_and_drops() {
        let mut v = vox();
        let at = [10, 64, 10];
        assert_eq!((v.store_count(at, 297, 0), v.store_take(at, 297, 0, 5), v.store_view(at).is_none()), (0, 0, true), "no store: zero, no panic");
        assert_eq!(v.store_put(at, 11, &ItemStack::new(297, 10, 0)), 0);
        assert_eq!(v.store_put(at, 11, &ItemStack::new(297, 4, 0)), 0);
        assert_eq!((v.store_count(at, 297, 0), v.store_view(at).map(|s| s.prof)), (14, Some(11)));
        assert_eq!(v.store_take(at, 297, 0, 6), 6);
        assert_eq!(v.store_count(at, 297, 0), 8);
        // a store holds `stores.slots` (9) stacks: ten different items leave one over
        let other = [11, 64, 10];
        let left: i32 = (1..=10).map(|i| v.store_put(other, 8, &ItemStack::new(256 + i, 1, 0))).sum();
        assert_eq!((left, v.store_view(other).unwrap().items.len()), (1, 9));
        // breaking the workstation loses the items
        assert!(v.store_drop_at(at));
        assert!(!v.store_drop_at(at));
        assert_eq!((v.store_count(at, 297, 0), v.store_view(at).is_none()), (0, true));
    }

    #[test]
    fn vox_a5_breaking_the_workstation_loses_the_items_and_other_blocks_do_not() {
        let mut w = flat(VoxConfig::default());
        let (at, other) = ([5, 61, 5], [7, 61, 5]);
        // a butcher's block (209) and a smoker-less neighbour: the store of the butcher stays while the block stands
        put(&mut w, 5, 61, 5, 209, 0);
        let v = w.vox.as_mut().unwrap();
        v.store_put(at, Prof::Butcher.id(), &ItemStack::new(320, 3, 0));
        v.store_put(other, Prof::Butcher.id(), &ItemStack::new(320, 3, 0));
        w.vox_poi_hook(5, 61, 5);
        assert_eq!(w.vox.as_ref().unwrap().store_count(at, 320, 0), 3, "the same workstation: nothing lost");
        w.vox_poi_hook(6, 61, 5);
        assert_eq!(w.vox.as_ref().unwrap().stores.len(), 2, "a change elsewhere touches nothing");
        put(&mut w, 5, 61, 5, 0, 0);
        w.vox_poi_hook(5, 61, 5);
        let v = w.vox.as_ref().unwrap();
        assert!(v.store_view(at).is_none(), "the station is gone, its items are lost (not dropped)");
        assert_eq!(v.store_count(other, 320, 0), 3, "the other store was not looked at");
        w.vox_poi_hook(7, 61, 5);
        assert!(w.vox.as_ref().unwrap().stores.is_empty(), "no workstation stands at the other store: it goes with its first look");
    }

    #[test]
    fn vox_a5_a_world_with_the_overhaul_off_has_no_stores_to_check() {
        let mut w = World::new(true);
        w.vox_poi_hook(1, 2, 3);
        w.vox_stores_block_changed(1, 2, 3);
        assert!(w.vox.is_none());
    }
}
