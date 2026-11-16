//! Audit 1115 helpers: villagers already loaded when the overhaul is installed, a chest a villager changed, a village whose Ledger block is gone.

use super::*;
use crate::entity::Entity;

impl World {
    /// The overhaul was installed after chunks had loaded (the spawn area of a world is made before the host sets `vox`): a loaded villager whose `Vox`
    /// was kept raw while the switch was still off now gets its record (a newer-format one stays raw), and with `fresh_world` a villager of the
    /// generated villages that has none is made jobless (VOX-JOBLESS), as a villager of a village generated with the overhaul on is.
    pub fn vox_adopt_loaded(&mut self, fresh_world: bool) {
        if self.vox.is_none() {
            return;
        }
        let ids: Vec<u64> = self.entity_map.iter().filter(|(_, e)| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Villager)).map(|(id, _)| *id).collect();
        for id in ids {
            let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { continue };
            if m.vil.vox.is_none() {
                let parsed = m.vil.vox_raw.as_deref().and_then(super::nbt::vox_from_nbt);
                if let Some(v) = parsed {
                    m.vil.vox = Some(share(v));
                    m.vil.vox_raw = None;
                } else if fresh_world && m.vil.vox_raw.is_none() && m.vil.offers.is_none() {
                    self.vox_jobless_spawn(&mut m);
                }
            }
            self.entity_map.insert(id, Entity::PathMob(m));
        }
    }

    /// A villager changed the inventory of the chest at a cell: its chunk is saved (`notifyBlockEntityChanged`) and the comparators next to it update.
    pub(in crate::world) fn vox_chest_changed(&mut self, x: i32, y: i32, z: i32) {
        self.block_entity_mark_dirty(x, y, z);
    }

    /// A village whose Ledger block was broken has no Ledger any more (checked once a day, where the block's chunk is loaded).
    pub(in crate::world) fn vox_ledgers_check(&mut self) {
        let ledgers: Vec<(usize, crate::chunk::BlockPos)> = match self.vox.as_ref() {
            Some(v) => v.villages.iter().enumerate().filter_map(|(i, r)| r.ledger.map(|l| (i, l))).collect(),
            None => return,
        };
        for (i, l) in ledgers {
            let id = self.vox_block(l.x, l.y, l.z);
            if id >= 0 && id != mc_backports::ids::LEDGER as i32 {
                if let Some(v) = self.vox.as_mut() {
                    v.villages[i].ledger = None;
                }
            }
        }
    }
}
