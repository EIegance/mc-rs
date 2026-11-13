//! VOX moving house (alpha 2, package E3, `vox_village_life`): a villager with a bad home or workstation moves into a better free one at dawn.
//! E0 moved the alpha-1 code here unchanged and added the hook; E3 replaces it (`docs/extensions/villagers/ALPHA2.md` E3). With `vox_village_life` off the alpha-1
//! code must keep running (each switch off = alpha-1 behaviour).

use super::rules::hint;
use super::scan::RoomState;
use super::DawnV;
use super::*;
use crate::vox_ext::types::flag;
use std::sync::Arc;

impl World {
    /// The per-villager dawn slot of moving (E3): alpha-1 body until then (a bad home looks at free beds, a too small work area at free workstations).
    pub(in crate::world) fn vox_moving_dawn(&mut self, d: &DawnV, v: &mut VoxVillager) {
        let home_bad = d.report.iter().any(|r| matches!(r.need, Need::HomeSpace | Need::HomeDecor) && r.state != NeedState::Met);
        if home_bad {
            self.vox_better_bed(d.cfg, v, d.at, d.id);
        }
        if let Some((p, j)) = d.role {
            if d.report.iter().any(|r| r.need == Need::RoleBasic && r.state != NeedState::Met && r.hint == hint::WORK_AREA_TOO_SMALL) {
                self.vox_better_job(d.cfg, v, p, j, d.at, d.id);
            }
        }
    }

    /// Moves a villager whose home is too small or bare into a free bed whose room is good (round 17).
    fn vox_better_bed(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, at: (i32, i32, i32), me: u64) {
        let beds = self.vox_poi_near(at.0, at.1, at.2, cfg.beds_search_radius, 16, |id| id == 26);
        let mut tried = 0;
        for p in beds {
            let b = [p.x, p.y, p.z];
            if v.bed == Some(b) || self.vox_claimed_by_other(false, b, me) || self.vox_block(p.x, p.y + 1, p.z) != 0 {
                continue;
            }
            tried += 1;
            if tried > 2 {
                break;
            }
            let r = self.vox_room(cfg, b);
            if r.state == RoomState::Ok && r.space() >= cfg.needs_home_min_space && r.cats.count_ones() as i32 >= cfg.needs_home_decor_min {
                v.bed = Some(b);
                return;
            }
        }
    }

    /// Moves a villager whose work area is too small to a free workstation of its kind whose area is good.
    fn vox_better_job(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, p: Prof, job: [i32; 3], at: (i32, i32, i32), me: u64) {
        let Some(ws) = p.workstation() else { return };
        let cands = self.vox_poi_near(at.0, at.1, at.2, cfg.jobs_search_radius, cfg.jobs_search_vertical, |id| id == ws);
        let mut tried = 0;
        for c in cands {
            let pos = [c.x, c.y, c.z];
            if pos == job || self.vox_claimed_by_other(true, pos, me) {
                continue;
            }
            tried += 1;
            if tried > 2 {
                break;
            }
            let r = self.vox_role(cfg, p, pos, 1);
            if r.basic {
                v.job = Some(pos);
                v.flags &= !flag::WORKED;
                return;
            }
        }
    }
}
