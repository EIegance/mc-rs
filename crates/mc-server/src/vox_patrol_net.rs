//! The server's side of the Guards tab (alpha 2, package E1; `mc_net::vox_channel` kinds 7 Guards and 8 PatrolEdit, `docs/extensions/villagers/ALPHA2.md` E1).
//! `vox_net.rs` calls these. Only Kings may edit (`mc_core::vox_ext::ledger::role_of`).

use mc_core::vox_ext::ledger::{self, Role};
use mc_core::world::World;
use mc_net::vox_channel::{self as ch, GuardRow, Message, PatrolRow};

use crate::Net;

/// How close (blocks) to the village's Ledger a King must stand to edit its patrols.
const EDIT_REACH: f64 = 48.0;

/// The Guards message of village `vi` (record index): the patrols, the guards with their rank, merit, form, morale, gear and billet. `None` while `vox_patrols` is off;
/// a village without patrols gets an empty one (sync audit 1116 #5: the tab of a Ledger that has it open clears when the last patrol goes).
pub fn guards_message(world: &World, vi: usize) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    if !vox.cfg.parts.patrols_on() {
        return None;
    }
    let v = vox.villages.get(vi)?;
    let patrols = v.patrols.iter().take(ch::MAX_PATROLS).map(|q| PatrolRow { id: q.id, name: q.name.clone(), pin: q.pin, sector: q.sector }).collect();
    let guards = world
        .vox_guards_of(vi)
        .iter()
        .take(ch::MAX_GUARDS)
        .map(|g| GuardRow {
            entity: g.nid,
            rank: g.g.rank,
            merit: g.g.merit,
            form: g.g.form_sum().clamp(0, 255) as u8,
            morale: g.g.morale.clamp(0, 100) as u8,
            patrol: g.g.patrol,
            level: g.level.clamp(1, 5) as u8,
            armour: g.g.armour_tier.clamp(0, 3) as u8,
            weapon: g.g.weapon_tier.clamp(0, 3) as u8,
            billeted: g.g.billet.is_some(),
        })
        .collect();
    let sectors = mc_core::vox_ext::ranks::sector_count(&vox.cfg, v.radius.max(16)).clamp(1, 16) as u8;
    Some(Message::Guards { village: v.id, coverage: v.coverage, tier: v.tier, sectors, patrols, guards })
}

impl Net {
    /// A PatrolEdit of player `idx` (move a guard to a patrol, pin a patrol to a sector, garrison on/off, rename): refused for non-Kings, with a chat line; the answer
    /// is a fresh Guards message.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn vox_patrol_edit(&mut self, world: &mut World, idx: usize, village: i32, op: u8, entity: i32, patrol: u8, sector: i8, name: &str) {
        // `server-hardening` (audit 1122 #1): one edit per sender per `VOX_EDIT_GAP` ticks (every edit, refused ones too, scans the entities and answers the
        // village's whole guard list)
        // (packets audit 1125 S1: a short gap without the switch too)
        if self.ticks.wrapping_sub(self.players[idx].vox_patrol_tick) < crate::hardening::gap(self.hardening, crate::hardening::VOX_EDIT_GAP) {
            return;
        }
        self.players[idx].vox_patrol_tick = self.ticks;
        let Some(vox) = world.vox.as_ref() else { return };
        let Some(vi) = vox.villages.iter().position(|v| v.id == village) else { return };
        let player = self.players[idx].name.clone();
        let rec = &vox.villages[vi];
        if ledger::role_of(rec, &player) != Role::King {
            self.vox_chat(idx, "Only a King of this village may command its guards.");
            self.vox_answer_guards(world, vi, idx);
            return;
        }
        // the King is at the Ledger (as for the village edits)
        let near = rec.ledger.is_none_or(|l| {
            world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
                let (dx, dz) = (p.base().x - f64::from(l.x), p.base().z - f64::from(l.z));
                dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH
            })
        });
        if !near {
            self.vox_chat(idx, "You are too far from the Ledger.");
            self.vox_answer_guards(world, vi, idx);
            return;
        }
        if let Err(e) = world.vox_patrol_edit_apply(vi, op, entity, patrol, sector, name) {
            self.vox_chat(idx, e);
        }
        self.vox_refresh_guards(world, vi, idx);
    }

    /// The Guards message of village `vi` to the sender alone (a refused edit changed nothing: nobody else needs it, audit 1122 #1).
    fn vox_answer_guards(&mut self, world: &World, vi: usize, sender: usize) {
        if let Some(m) = guards_message(world, vi) {
            if self.players[sender].vox_registered {
                self.vox_send(sender, &m);
            }
        }
    }

    /// The Guards message of village `vi` to its viewers (sync audit 1116 #2: the sender and every other player who has its Ledger open).
    fn vox_refresh_guards(&mut self, world: &World, vi: usize, sender: usize) {
        let Some(m) = guards_message(world, vi) else { return };
        for i in self.vox_viewers(world, vi, sender) {
            if self.players[i].vox_registered {
                self.vox_send(i, &m);
            }
        }
    }
}
