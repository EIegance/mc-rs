//! VOX moving house (alpha 2, package E3, `vox_village_life`): a villager with a bad home or workstation moves into a better free one at dawn.
//! With `vox_village_life` off the alpha-1 code runs (a free bed whose room is good, a free workstation whose area is good); with it on the user's rule
//! (round 17): home score = space met + decor categories, a move needs a higher score and space, a worker takes a better role tier, one move per
//! villager per 2 days, guards are billeted by E2 and skipped.

use super::rules::hint;
use super::scan::RoomState;
use super::DawnV;
use super::*;
use crate::vox_ext::home_score as hs;
use crate::vox_ext::types::flag;
use std::sync::Arc;

impl World {
    /// The per-villager dawn slot of moving (E3).
    pub(in crate::world) fn vox_moving_dawn(&mut self, d: &DawnV, v: &mut VoxVillager) {
        if d.cfg.parts.village_life {
            self.vox_moving_v2(d, v);
            return;
        }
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

    /// Alpha 2: the scored move.
    fn vox_moving_v2(&mut self, d: &DawnV, v: &mut VoxVillager) {
        let cfg = d.cfg;
        if v.prof == Prof::Guard || v.prof == Prof::Bandit || !hs::cooled_down(d.day, v.moved_day, cfg.moving_cooldown_days) {
            return;
        }
        let home_bad = v.bed.is_none() || d.report.iter().any(|r| matches!(r.need, Need::HomeSpace | Need::HomeDecor) && matches!(r.state, NeedState::Unmet | NeedState::Warn));
        if home_bad && self.vox_move_bed(cfg, v, d.at, d.id) {
            v.moved_day = d.day;
            return;
        }
        if let Some((p, j)) = d.role {
            if p != Prof::Guard && self.vox_move_job(cfg, v, p, j, d.at, d.id) {
                v.moved_day = d.day;
            }
        }
    }

    /// The score of the home around a bed head (`None`: not a room / unknown) and whether its space is met.
    fn vox_home_score(&mut self, cfg: &VoxConfig, bed: [i32; 3]) -> Option<(i32, bool)> {
        let r = self.vox_room(cfg, bed);
        if r.state != RoomState::Ok {
            return None;
        }
        let ok = r.space() >= cfg.needs_home_min_space;
        Some((hs::home_score(cfg.moving_space_score, cfg.moving_decor_cap, ok, r.cats), ok))
    }

    /// Moves into the best free bed of at most `moving_candidates` looked at (within `moving_radius`); true when it moved.
    fn vox_move_bed(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, at: (i32, i32, i32), me: u64) -> bool {
        let current = v.bed.and_then(|b| self.vox_home_score(cfg, b)).map_or(-1, |s| s.0);
        let beds = self.vox_poi_near(at.0, at.1, at.2, cfg.moving_radius, 16, |id| id == 26);
        let (mut tried, mut best): (i32, Option<([i32; 3], i32)>) = (0, None);
        for p in beds {
            let b = [p.x, p.y, p.z];
            if v.bed == Some(b) || self.vox_claimed_by_other(false, b, me) || self.vox_block(p.x, p.y + 1, p.z) != 0 {
                continue;
            }
            tried += 1;
            if tried > cfg.moving_candidates {
                break;
            }
            let Some((score, ok)) = self.vox_home_score(cfg, b) else { continue };
            if hs::moves_to(best.map_or(current, |x| x.1), score, ok) {
                best = Some((b, score));
            }
        }
        match best {
            Some((b, _)) => {
                v.bed = Some(b);
                true
            }
            None => false,
        }
    }

    /// Swaps to a free workstation of its kind whose role tier is higher; true when it moved.
    fn vox_move_job(&mut self, cfg: &Arc<VoxConfig>, v: &mut VoxVillager, p: Prof, job: [i32; 3], at: (i32, i32, i32), me: u64) -> bool {
        let Some(ws) = p.workstation() else { return false };
        let cur = self.vox_role(cfg, p, job, 1);
        if cur.unknown {
            return false;
        }
        let cur_tier = hs::role_tier(cur.basic, cur.adv);
        if cur_tier >= 2 {
            return false;
        }
        let cands = self.vox_poi_near(at.0, at.1, at.2, cfg.moving_radius, cfg.jobs_search_vertical, |id| id == ws);
        let (mut tried, mut best): (i32, Option<([i32; 3], i32)>) = (0, None);
        for c in cands {
            let pos = [c.x, c.y, c.z];
            if pos == job || self.vox_claimed_by_other(true, pos, me) {
                continue;
            }
            tried += 1;
            if tried > cfg.moving_candidates {
                break;
            }
            let r = self.vox_role(cfg, p, pos, 1);
            let t = hs::role_tier(r.basic, r.adv);
            if !r.unknown && t > best.map_or(cur_tier, |x| x.1) {
                best = Some((pos, t));
            }
        }
        match best {
            Some((pos, _)) => {
                v.job = Some(pos);
                v.flags &= !flag::WORKED;
                true
            }
            None => false,
        }
    }

    /// Alpha 1: moves a villager whose home is too small or bare into a free bed whose room is good (round 17).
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

    /// Alpha 1: moves a villager whose work area is too small to a free workstation of its kind whose area is good.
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
