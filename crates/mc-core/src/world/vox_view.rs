//! VOX: the read side the network code uses (the trading screen's Needs, the Ledger UI's VillageInfo). No state of its own: it reads `World.vox` and the
//! villagers' `vil.vox`. A villager belongs to the village whose Ledger is nearest within [`VOX_VILLAGE_REACH`] blocks (the village records are matched
//! to the 1.6.4 villages by WP-C's `VoxId`; until then the Ledger is the link, which is also what the UI needs: no Ledger, no Ledger UI).

use super::World;
use crate::entity::{Entity, MobKind};
use crate::vox_ext::view::{self, VillageStats};
use crate::vox_ext::ledger::{LedgerSetup, SetupConsul, SetupRoom, LEDGER_ROOM_MIN};
use crate::vox_ext::{Prof, VoxVillager};
use crate::world::vox::scan::RoomState;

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
        self.vox_record_nearest(|r| Some(d2(r.center)).filter(|d| *d <= lim))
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

    /// Whether the cell is inside a village: the rule a Ledger's claim needs (a vanilla village within 32 blocks of its radius, the one `vox_village_at` records it in).
    pub fn vox_ledger_in_village(&self, pos: [i32; 3]) -> bool {
        self.vox.is_some() && self.villages.nearest_village(pos[0], pos[1], pos[2], 32).is_some()
    }

    /// The setup status of the Ledger block at `pos` (the three rules of a claim: inside a village, a big enough room, an unemployed villager to claim it). None with the
    /// overhaul off. Reads the world (the room flood), so the server asks it at most about once a second per open setup screen.
    pub fn vox_ledger_setup(&mut self, pos: (i32, i32, i32)) -> Option<LedgerSetup> {
        let cfg = self.vox.as_ref()?.cfg.clone();
        let p = [pos.0, pos.1, pos.2];
        let inside = self.vox_ledger_in_village(p);
        let (village_id, village_name) = match self.vox_village_by_centre(pos.0, pos.1, pos.2).and_then(|i| self.vox.as_ref()?.villages.get(i)) {
            Some(v) if inside => (v.id, v.name.clone()),
            _ => (-1, String::new()),
        };
        // the nearest village of the world, inside or not
        let nearest = self.villages.list.iter().map(|&v| &self.villages.arena[v]).map(|v| {
            let d = [v.center.0 - pos.0, v.center.1 - pos.1, v.center.2 - pos.2].map(f64::from);
            ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt(), v.radius)
        });
        let (distance, radius) = nearest.min_by(|a, b| a.0.total_cmp(&b.0)).map_or((-1, 0), |(d, r)| (d.round() as i32, r));
        let (room, floor) = match self.vox_ledger_room(&cfg, p) {
            None => (SetupRoom::NoSpace, 0),
            Some(r) => match r.state {
                RoomState::Unknown => (SetupRoom::Unknown, 0),
                RoomState::NotInRoom => (SetupRoom::Open, 0),
                RoomState::Ok if r.eff >= f64::from(LEDGER_ROOM_MIN) => (SetupRoom::Ok, r.eff as i32),
                RoomState::Ok => (SetupRoom::TooSmall, r.eff as i32),
            },
        };
        // who claims it: a villager already holding it, else the unemployed ones near (the claim search's reach)
        let (mut claimed, mut free) = (false, 0);
        for id in self.vox_villagers_near(f64::from(pos.0), f64::from(pos.1), f64::from(pos.2), f64::from(cfg.jobs_search_radius), f64::from(cfg.jobs_search_vertical)) {
            let Some(Entity::PathMob(m)) = self.entity_map.get(&id) else { continue };
            let Some(v) = m.vil.vox.as_deref() else { continue };
            if v.job == Some(p) && matches!(v.prof, Prof::Unemployed | Prof::Consul) {
                claimed = true;
            } else if v.prof == Prof::Unemployed && v.job.is_none() && m.age >= 0 {
                free += 1;
            }
        }
        let consul = if claimed {
            SetupConsul::Claimed
        } else if free > 0 {
            SetupConsul::Free
        } else {
            SetupConsul::None
        };
        Some(LedgerSetup { inside, village_id, village_name, distance, radius, room, floor, consul, free })
    }

    /// The villagers (with VOX state) of village `vi`, in entity id order.
    pub fn vox_villagers_of(&self, vi: usize) -> Vec<VillagerInfo> {
        let mut out: Vec<VillagerInfo> = self
            .entity_map
            .iter()
            .filter_map(|(&id, e)| match e {
                Entity::PathMob(m) if m.kind == MobKind::Villager => {
                    let vox = m.vil.vox.as_deref()?;
                    (self.vox_village_of_villager(id) == Some(vi)).then(|| VillagerInfo { eid: id, network_id: m.base.network_id, vox: vox.clone(), adult: m.age >= 0 })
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
