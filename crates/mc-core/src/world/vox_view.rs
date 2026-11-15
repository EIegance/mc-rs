//! VOX: the read side the network code uses (the trading screen's Needs, the Ledger UI's VillageInfo). No state of its own: it reads `World.vox` and the
//! villagers' `vil.vox`. A villager belongs to the village whose Ledger is nearest within [`VOX_VILLAGE_REACH`] blocks (the village records are matched
//! to the 1.6.4 villages by WP-C's `VoxId`; until then the Ledger is the link, which is also what the UI needs: no Ledger, no Ledger UI).

use super::World;
use crate::entity::{Entity, MobKind};
use crate::vox_ext::view::{self, VillageStats};
use crate::vox_ext::VoxVillager;

/// How far (blocks, horizontally) from its Ledger a villager still belongs to a village.
pub const VOX_VILLAGE_REACH: f64 = 96.0;

/// One villager of a village, as the Ledger UI lists it.
#[derive(Clone, Debug)]
pub struct VillagerInfo {
    pub eid: u64,
    pub network_id: i32,
    pub vox: VoxVillager,
    pub adult: bool,
}

impl World {
    /// The VOX state of a villager (`None`: not a villager, or VOX is off for it).
    pub fn vox_villager(&self, eid: u64) -> Option<&VoxVillager> {
        match self.entity_map.get(&eid) {
            Some(Entity::PathMob(m)) if m.kind == MobKind::Villager => m.vil.vox.as_deref(),
            _ => None,
        }
    }

    /// The entity of a network id (the Ledger UI names villagers by it), if it is a villager.
    pub fn vox_villager_by_network_id(&self, nid: i32) -> Option<u64> {
        // (the index of the ticking entities: a scan of the map per packet was a flood's cost, audit 1115 #3)
        let id = self.entity_by_network_id(nid)?;
        matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if m.kind == MobKind::Villager).then_some(id)
    }

    /// The village (an index of `World.vox.villages`) whose Ledger is nearest to the point, within the reach.
    pub fn vox_village_near(&self, x: f64, z: f64) -> Option<usize> {
        let vox = self.vox.as_ref()?;
        let reach2 = VOX_VILLAGE_REACH * VOX_VILLAGE_REACH;
        vox.villages
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let l = v.ledger?;
                let (dx, dz) = (f64::from(l.x) + 0.5 - x, f64::from(l.z) + 0.5 - z);
                let d = dx * dx + dz * dz;
                (d <= reach2).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The record of the vanilla village around a point (the match of `vox_village_at`, without creating one).
    fn vox_village_by_centre(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let a = self.villages.arena.get(self.villages.nearest_village(x, y, z, 32)?)?;
        let (c, lim) = (a.center, i64::from(a.radius + 16) * i64::from(a.radius + 16));
        let d2 = |p: (i32, i32, i32)| -> i64 { (0..3).map(|k| [p.0 - c.0, p.1 - c.1, p.2 - c.2][k]).map(|d| i64::from(d) * i64::from(d)).sum() };
        self.vox.as_ref()?.villages.iter().position(|r| d2(r.center) <= lim)
    }

    /// The village of a villager (by where it stands).
    pub fn vox_village_of_villager(&self, eid: u64) -> Option<usize> {
        match self.entity_map.get(&eid) {
            Some(Entity::PathMob(m)) if m.kind == MobKind::Villager => {
                // the nearest Ledger's village, else the record of the vanilla village around it (a village shows its numbers before it has a Ledger)
                self.vox_village_near(m.base.x, m.base.z).or_else(|| self.vox_village_by_centre(m.base.x.floor() as i32, m.base.y.floor() as i32, m.base.z.floor() as i32))
            }
            _ => None,
        }
    }

    /// The village whose Ledger block is exactly here.
    pub fn vox_village_with_ledger(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        self.vox.as_ref()?.villages.iter().position(|v| v.ledger.is_some_and(|l| (l.x, l.y, l.z) == (x, y, z)))
    }

    /// The villagers (with VOX state) of village `vi`, in entity id order.
    pub fn vox_villagers_of(&self, vi: usize) -> Vec<VillagerInfo> {
        let mut out: Vec<VillagerInfo> = self
            .entity_map
            .iter()
            .filter_map(|(&id, e)| match e {
                Entity::PathMob(m) if m.kind == MobKind::Villager => {
                    let vox = m.vil.vox.as_deref()?;
                    (self.vox_village_near(m.base.x, m.base.z) == Some(vi)).then(|| VillagerInfo { eid: id, network_id: m.base.network_id, vox: vox.clone(), adult: m.age >= 0 })
                }
                _ => None,
            })
            .collect();
        out.sort_by_key(|v| v.eid);
        out
    }

    /// The numbers of village `vi` for the UI (the adults and the guards' morale counted from the villagers, the rest from the record).
    pub fn vox_village_stats(&self, vi: usize) -> Option<(VillageStats, Vec<VillagerInfo>)> {
        let vox = self.vox.as_ref()?;
        let village = vox.villages.get(vi)?;
        let villagers = self.vox_villagers_of(vi);
        let adults = villagers.iter().filter(|v| v.adult).count() as i32;
        let guards: Vec<i32> = villagers.iter().filter_map(|v| v.vox.guard.as_ref().map(|g| g.morale)).collect();
        Some((view::village_stats(&vox.cfg, village, adults, &guards, self.time), villagers))
    }
}
